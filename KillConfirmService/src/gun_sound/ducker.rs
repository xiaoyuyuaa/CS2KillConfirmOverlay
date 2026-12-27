// SPDX-License-Identifier: AGPL-3.0-or-later
// Process-session ducking concept adapted from cs2-customizer (GPL-3.0-or-later):
// https://github.com/gufan0000/cs2-customizer/blob/main/core/audio/game_audio_ducker.py

use std::ffi::OsString;
use std::fs;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tracing::{debug, info, warn};
use windows::Win32::Foundation::{BOOL, CloseHandle};
use windows::Win32::Media::Audio::{
    IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume,
    MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::{Interface, PWSTR};

use super::profiles::{DEFAULT_RELEASE_MS, DuckPlan};

const TARGET_PROCESS_NAMES: &[&str] = &["cs2.exe", "csgo.exe"];
const SESSION_CACHE_MAX_AGE: Duration = Duration::from_secs(3);
const PREWARM_MAX_AGE: Duration = Duration::from_secs(2);
const STALE_STATE_MAX_AGE_SECONDS: u64 = 12 * 3600;
const RELEASE_TICK: Duration = Duration::from_millis(15);

#[derive(Default)]
struct DuckerStatus {
    available: AtomicBool,
    ducked: AtomicBool,
}

enum Command {
    Duck(DuckPlan),
    RestoreNow,
    Prewarm,
    Shutdown,
}

pub struct GunAudioDucker {
    tx: Sender<Command>,
    join: Mutex<Option<JoinHandle<()>>>,
    status: Arc<DuckerStatus>,
}

impl GunAudioDucker {
    pub fn new(state_path: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel();
        let status = Arc::new(DuckerStatus::default());
        let thread_status = Arc::clone(&status);
        let handle = thread::Builder::new()
            .name("gun-audio-ducker".to_string())
            .spawn(move || ducker_thread(state_path, rx, thread_status))
            .ok();
        if handle.is_none() {
            warn!("failed to start gun audio ducker thread");
        }
        Self {
            tx,
            join: Mutex::new(handle),
            status,
        }
    }

    pub fn available(&self) -> bool {
        self.status.available.load(Ordering::Acquire)
    }

    pub fn duck(&self, plan: DuckPlan) -> bool {
        if !self.available() {
            return false;
        }
        self.tx.send(Command::Duck(plan)).is_ok()
    }

    pub fn prewarm(&self) {
        if self.available() {
            let _ = self.tx.send(Command::Prewarm);
        }
    }

    pub fn restore_now(&self) {
        let _ = self.tx.send(Command::RestoreNow);
    }

    pub fn shutdown(&self) {
        let _ = self.tx.send(Command::Shutdown);
        let handle = self.join.lock().ok().and_then(|mut guard| guard.take());
        if let Some(handle) = handle {
            let _ = handle.join();
        }
    }
}

impl Drop for GunAudioDucker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[derive(Clone)]
struct LiveSession {
    key: String,
    process_name: String,
    volume: ISimpleAudioVolume,
    original: Option<f32>,
}

struct ReleaseState {
    from: f32,
    started: Instant,
    ends: Instant,
    duration: Duration,
}

struct DuckerEngine {
    state_path: PathBuf,
    sessions: Vec<LiveSession>,
    last_scan: Option<Instant>,
    active: bool,
    sustain_ratio: f32,
    current_ratio: f32,
    release_ms: u32,
    hold_until: Option<Instant>,
    peak_deadline: Option<Instant>,
    release: Option<ReleaseState>,
}

struct ComGuard;

impl Drop for ComGuard {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

fn ducker_thread(state_path: PathBuf, rx: mpsc::Receiver<Command>, status: Arc<DuckerStatus>) {
    let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if initialized.is_err() {
        warn!("Core Audio COM initialization failed; gun audio ducking is unavailable");
        return;
    }
    let _com_guard = ComGuard;

    let enumerator: IMMDeviceEnumerator = match unsafe {
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
    } {
        Ok(enumerator) => enumerator,
        Err(error) => {
            warn!("failed to create Core Audio device enumerator: {error}");
            return;
        }
    };
    status.available.store(true, Ordering::Release);

    let mut engine = DuckerEngine::new(state_path);
    engine.recover_if_needed(&enumerator);
    engine.run(&enumerator, rx, &status);
}

impl DuckerEngine {
    fn new(state_path: PathBuf) -> Self {
        Self {
            state_path,
            sessions: Vec::new(),
            last_scan: None,
            active: false,
            sustain_ratio: 0.18,
            current_ratio: 1.0,
            release_ms: DEFAULT_RELEASE_MS,
            hold_until: None,
            peak_deadline: None,
            release: None,
        }
    }

    fn run(
        &mut self,
        enumerator: &IMMDeviceEnumerator,
        rx: mpsc::Receiver<Command>,
        status: &DuckerStatus,
    ) {
        loop {
            self.advance(Instant::now());
            let timeout = self.next_timeout(Instant::now());
            match rx.recv_timeout(timeout) {
                Ok(Command::Duck(plan)) => self.on_duck(enumerator, plan),
                Ok(Command::RestoreNow) => self.finish_restore(),
                Ok(Command::Prewarm) => self.on_prewarm(enumerator),
                Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
                    self.finish_restore();
                    break;
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            status.ducked.store(self.active, Ordering::Release);
        }
    }

    fn advance(&mut self, now: Instant) {
        if let Some(deadline) = self.peak_deadline {
            if now >= deadline {
                self.peak_deadline = None;
                if self.active {
                    let sustain = self.sustain_ratio;
                    self.apply_ratio(sustain);
                }
            }
        }

        if let Some(release) = self.release.as_ref() {
            let progress = if release.duration.is_zero() {
                1.0
            } else {
                (now.saturating_duration_since(release.started).as_secs_f32()
                    / release.duration.as_secs_f32())
                .clamp(0.0, 1.0)
            };
            if progress >= 1.0 {
                self.finish_restore();
            } else {
                let ratio = release.from + (1.0 - release.from) * progress;
                self.apply_ratio(ratio);
            }
        } else if self.active {
            if let Some(hold_until) = self.hold_until {
                if now >= hold_until {
                    self.begin_release(now);
                }
            }
        }
    }

    fn next_timeout(&self, now: Instant) -> Duration {
        let mut timeout = Duration::from_millis(250);
        if let Some(release) = self.release.as_ref() {
            timeout = timeout.min(
                release
                    .ends
                    .saturating_duration_since(now)
                    .max(Duration::from_millis(1)),
            );
            timeout = timeout.min(RELEASE_TICK);
        } else if self.active {
            if let Some(deadline) = self.peak_deadline {
                timeout = timeout.min(
                    deadline
                        .saturating_duration_since(now)
                        .max(Duration::from_millis(1)),
                );
            }
            if let Some(hold_until) = self.hold_until {
                timeout = timeout.min(
                    hold_until
                        .saturating_duration_since(now)
                        .max(Duration::from_millis(1)),
                );
            }
        }
        timeout.max(Duration::from_millis(1))
    }

    fn on_prewarm(&mut self, enumerator: &IMMDeviceEnumerator) {
        let stale = self
            .last_scan
            .map(|instant| instant.elapsed() >= PREWARM_MAX_AGE)
            .unwrap_or(true);
        if self.sessions.is_empty() || stale {
            self.scan_sessions(enumerator);
        }
    }

    fn on_duck(&mut self, enumerator: &IMMDeviceEnumerator, plan: DuckPlan) {
        let stale = self
            .last_scan
            .map(|instant| instant.elapsed() >= SESSION_CACHE_MAX_AGE)
            .unwrap_or(true);
        if self.sessions.is_empty() || stale {
            self.scan_sessions(enumerator);
        }
        if self.sessions.is_empty() {
            self.finish_restore();
            debug!("no running cs2.exe/csgo.exe audio session was found for ducking");
            return;
        }

        let now = Instant::now();
        if !self.active {
            for session in &mut self.sessions {
                session.original = unsafe { session.volume.GetMasterVolume().ok() };
            }
            self.active = true;
            self.hold_until = None;
            self.release = None;
        } else if self.release.is_some() {
            self.release = None;
        }

        self.sustain_ratio = plan.sustain_ratio.clamp(0.0, 1.0);
        self.release_ms = self.release_ms.max(plan.release_ms);
        let hold = Duration::from_secs_f32(plan.hold_seconds.max(0.0));
        self.hold_until = Some(
            self.hold_until
                .map_or(now + hold, |current| current.max(now + hold)),
        );

        let peak = plan.peak_ratio.min(self.sustain_ratio);
        if plan.peak_ms > 0 && peak < self.sustain_ratio {
            self.apply_ratio(peak);
            self.peak_deadline = Some(now + Duration::from_millis(plan.peak_ms as u64));
        } else {
            self.apply_ratio(self.sustain_ratio);
            self.peak_deadline = None;
        }
        self.persist_state();
    }

    fn begin_release(&mut self, now: Instant) {
        self.hold_until = None;
        self.peak_deadline = None;
        let duration = Duration::from_millis(self.release_ms as u64);
        if duration.is_zero() {
            self.finish_restore();
            return;
        }
        self.release = Some(ReleaseState {
            from: self.current_ratio.clamp(0.0, 1.0),
            started: now,
            ends: now + duration,
            duration,
        });
    }

    fn finish_restore(&mut self) {
        if self.active {
            for session in &mut self.sessions {
                if let Some(original) = session.original {
                    let _ = unsafe { session.volume.SetMasterVolume(original, std::ptr::null()) };
                }
                session.original = None;
            }
        }
        self.active = false;
        self.sustain_ratio = 0.18;
        self.current_ratio = 1.0;
        self.release_ms = DEFAULT_RELEASE_MS;
        self.hold_until = None;
        self.peak_deadline = None;
        self.release = None;
        let _ = fs::remove_file(&self.state_path);
    }

    fn apply_ratio(&mut self, ratio: f32) {
        let ratio = ratio.clamp(0.0, 1.0);
        self.current_ratio = ratio;
        for session in &mut self.sessions {
            let Some(original) = session.original else {
                continue;
            };
            let target = (original * ratio).clamp(0.0, 1.0);
            let _ = unsafe { session.volume.SetMasterVolume(target, std::ptr::null()) };
        }
    }

    fn scan_sessions(&mut self, enumerator: &IMMDeviceEnumerator) {
        let scanned = unsafe { enumerate_target_sessions(enumerator) };
        let mut next = Vec::with_capacity(scanned.len());
        for mut session in scanned {
            let existing_original = self
                .sessions
                .iter()
                .find(|known| known.key == session.key)
                .and_then(|known| known.original);
            if self.active {
                let original = existing_original.or_else(|| unsafe {
                    session.volume.GetMasterVolume().ok()
                });
                session.original = original;
                if let Some(original) = original {
                    let target = (original * self.current_ratio).clamp(0.0, 1.0);
                    let _ = unsafe { session.volume.SetMasterVolume(target, std::ptr::null()) };
                }
            }
            next.push(session);
        }
        let had_sessions = !self.sessions.is_empty();
        self.sessions = next;
        self.last_scan = Some(Instant::now());
        if self.active {
            if self.sessions.is_empty() {
                self.finish_restore();
            } else if !had_sessions || self.sessions.iter().any(|session| session.original.is_some()) {
                self.persist_state();
            }
        }
    }

    fn persist_state(&mut self) {
        if !self.active {
            let _ = fs::remove_file(&self.state_path);
            return;
        }
        let sessions = self
            .sessions
            .iter()
            .filter_map(|session| {
                let original = session.original?;
                Some(PersistedDuckSession {
                    process_name: session.process_name.clone(),
                    original,
                    ducked: original * self.current_ratio,
                })
            })
            .collect::<Vec<_>>();
        if sessions.is_empty() {
            let _ = fs::remove_file(&self.state_path);
            return;
        }
        let payload = PersistedDuckState {
            timestamp: unix_seconds(),
            sessions,
        };
        if let Some(parent) = self.state_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        match serde_json::to_string_pretty(&payload) {
            Ok(json) => {
                if let Err(error) = fs::write(&self.state_path, json) {
                    debug!("failed to persist gun audio duck state: {error}");
                }
            }
            Err(error) => debug!("failed to serialize gun audio duck state: {error}"),
        }
    }

    fn recover_if_needed(&mut self, enumerator: &IMMDeviceEnumerator) {
        let payload = match read_persisted_state(&self.state_path) {
            Some(payload) => payload,
            None => {
                let _ = fs::remove_file(&self.state_path);
                return;
            }
        };

        let scanned = unsafe { enumerate_target_sessions(enumerator) };
        let mut recovered = 0usize;
        for session in &scanned {
            let Some(record) = payload
                .sessions
                .iter()
                .find(|record| record.process_name.eq_ignore_ascii_case(&session.process_name))
            else {
                continue;
            };
            let Ok(current) = (unsafe { session.volume.GetMasterVolume() }) else {
                continue;
            };
            if record.original > record.ducked + 0.03
                && current < record.original - 0.05
                && current <= record.ducked + 0.15
            {
                if unsafe { session.volume.SetMasterVolume(record.original, std::ptr::null()) }.is_ok()
                {
                    recovered += 1;
                }
            }
        }
        if recovered > 0 {
            info!("restored CS2 volume for {recovered} stale audio session(s)");
        }
        let _ = fs::remove_file(&self.state_path);
        self.sessions = scanned;
        self.last_scan = Some(Instant::now());
    }
}

#[derive(Serialize, Deserialize)]
struct PersistedDuckState {
    timestamp: u64,
    sessions: Vec<PersistedDuckSession>,
}

#[derive(Serialize, Deserialize)]
struct PersistedDuckSession {
    process_name: String,
    original: f32,
    ducked: f32,
}

fn read_persisted_state(path: &Path) -> Option<PersistedDuckState> {
    let contents = fs::read_to_string(path).ok()?;
    let payload = serde_json::from_str::<PersistedDuckState>(&contents).ok()?;
    let now = unix_seconds();
    if payload.timestamp == 0
        || now.saturating_sub(payload.timestamp) > STALE_STATE_MAX_AGE_SECONDS
        || payload.sessions.is_empty()
    {
        return None;
    }
    Some(payload)
}

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

unsafe fn enumerate_target_sessions(enumerator: &IMMDeviceEnumerator) -> Vec<LiveSession> {
    let device = match unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) } {
        Ok(device) => device,
        Err(error) => {
            debug!("failed to get default render endpoint: {error}");
            return Vec::new();
        }
    };
    let manager: IAudioSessionManager2 = match unsafe { device.Activate(CLSCTX_ALL, None) } {
        Ok(manager) => manager,
        Err(error) => {
            debug!("failed to activate audio session manager: {error}");
            return Vec::new();
        }
    };
    let list = match unsafe { manager.GetSessionEnumerator() } {
        Ok(list) => list,
        Err(error) => {
            debug!("failed to enumerate audio sessions: {error}");
            return Vec::new();
        }
    };
    let count = match unsafe { list.GetCount() } {
        Ok(count) => count,
        Err(error) => {
            debug!("failed to read audio session count: {error}");
            return Vec::new();
        }
    };

    let mut sessions = Vec::new();
    for index in 0..count {
        let control = match unsafe { list.GetSession(index) } {
            Ok(control) => control,
            Err(_) => continue,
        };
        let control2: IAudioSessionControl2 = match control.cast() {
            Ok(control) => control,
            Err(_) => continue,
        };
        let pid = match unsafe { control2.GetProcessId() } {
            Ok(pid) if pid != 0 => pid,
            _ => continue,
        };
        let Some(process_name) = process_name_for_pid(pid) else {
            continue;
        };
        if !TARGET_PROCESS_NAMES.contains(&process_name.as_str()) {
            continue;
        }
        let volume: ISimpleAudioVolume = match control.cast() {
            Ok(volume) => volume,
            Err(_) => continue,
        };
        if unsafe { volume.GetMasterVolume() }.is_err() {
            continue;
        }
        sessions.push(LiveSession {
            key: format!("{pid}:{index}:{process_name}"),
            process_name,
            volume,
            original: None,
        });
    }
    sessions
}

fn process_name_for_pid(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, BOOL(0), pid).ok()?;
        let mut buffer = [0u16; 1024];
        let mut length = buffer.len() as u32;
        let result = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        );
        let _ = CloseHandle(handle);
        result.ok()?;
        let path = OsString::from_wide(&buffer[..length as usize]);
        Path::new(&path)
            .file_name()
            .and_then(|name| name.to_str())
            .map(|name| name.to_ascii_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_stale_persisted_state() {
        let dir = std::env::temp_dir().join(format!("killconfirm-ducker-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("state.json");
        let payload = PersistedDuckState {
            timestamp: 1,
            sessions: vec![PersistedDuckSession {
                process_name: "cs2.exe".to_string(),
                original: 1.0,
                ducked: 0.18,
            }],
        };
        fs::write(&path, serde_json::to_string(&payload).unwrap()).unwrap();
        assert!(read_persisted_state(&path).is_none());
        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir(&dir);
    }
}

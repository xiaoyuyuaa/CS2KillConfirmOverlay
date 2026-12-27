// SPDX-License-Identifier: AGPL-3.0-or-later

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use gsi_cs2::Body;
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, RwLock};
use tokio::time::sleep;
use tracing::{debug, warn};

use crate::gun_sound::settings::{is_supported_audio_extension, normalize_style_name};
use crate::gun_sound::{held_weapon_gsi_name, is_eligible_local_player};
use crate::soundpack::sound::invalidate_audio_cache;
use crate::util::event_stream::detect_cs2_root;
use crate::util::input::{is_process_foreground, key_is_down};
use crate::util::logging::{local_state_dir, service_log};
use crate::util::state::AppState;

const SWITCH_SOUNDS_DIR_NAME: &str = "SwitchSounds";
const SETTINGS_FILE_NAME: &str = "switch-sound-settings.json";
const AUDIO_EXTENSIONS: [&str; 4] = ["wav", "mp3", "ogg", "m4a"];
const SWITCH_SOUND_OUTPUT_GAIN: f32 = 1.0;
const DEFAULT_HAND_SWITCH_KEY: u16 = 0x48;
const HAND_CAPTURE_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct SwitchSoundSettings {
    pub enabled: bool,
    pub style: String,
    pub hand_switch_enabled: bool,
    pub hand_switch_key: u16,
    pub hand_switch_keys: Vec<u16>,
}

impl Default for SwitchSoundSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            style: String::new(),
            hand_switch_enabled: true,
            hand_switch_key: DEFAULT_HAND_SWITCH_KEY,
            hand_switch_keys: Vec::new(),
        }
    }
}

impl SwitchSoundSettings {
    pub fn normalized(mut self) -> Result<Self, String> {
        self.style = normalize_style_name(&self.style)?.unwrap_or_default();
        if self.hand_switch_key > 0xFE || matches!(self.hand_switch_key, 1 | 2 | 4) {
            self.hand_switch_key = DEFAULT_HAND_SWITCH_KEY;
        }
        let mut keys = Vec::new();
        for key in self.hand_switch_keys {
            if is_hand_key_supported(key) && !keys.contains(&key) {
                keys.push(key);
                if keys.len() >= 16 {
                    break;
                }
            }
        }
        self.hand_switch_keys = keys;
        Ok(self)
    }

    pub fn active_style(&self) -> Option<&str> {
        (!self.style.is_empty()).then_some(self.style.as_str())
    }

    pub fn active_hand_switch_keys(&self) -> Vec<u16> {
        if !self.hand_switch_keys.is_empty() {
            return self.hand_switch_keys.clone();
        }
        if self.hand_switch_key == 0 {
            Vec::new()
        } else {
            vec![self.hand_switch_key]
        }
    }
}

fn is_hand_key_supported(key: u16) -> bool {
    (1..=254).contains(&key) && !matches!(key, 1 | 2 | 4)
}

pub struct SwitchSoundRuntime {
    state_root: PathBuf,
    sounds_root: PathBuf,
    settings: RwLock<SwitchSoundSettings>,
    tracker: Mutex<SwitchTracker>,
    capturing_hand_key: AtomicBool,
}

#[derive(Default)]
struct SwitchTracker {
    last_held: Option<String>,
    last_round: Option<u16>,
    player_eligible: bool,
}

impl SwitchTracker {
    fn reset(&mut self) {
        self.last_held = None;
    }
}

pub fn spawn_hand_switch_watcher(app_state: Arc<AppState>) {
    tokio::spawn(async move {
        let mut was_down: Vec<bool> = Vec::new();
        let mut was_capturing = false;
        let mut capture_started: Option<Instant> = None;
        let mut previous_keys = [false; 256];
        loop {
            if app_state.shutdown_tx.receiver_count() == 0 {
                break;
            }
            let runtime = &app_state.switch_sound;
            if runtime.is_capturing_hand_key() {
                if !was_capturing {
                    was_capturing = true;
                    capture_started = Some(Instant::now());
                    for key in 1..=254u16 {
                        previous_keys[key as usize] = key_is_down(key);
                    }
                }

                let mut captured = None;
                let mut cancel = false;
                for key in 1..=254u16 {
                    let down = key_is_down(key);
                    let was = previous_keys[key as usize];
                    previous_keys[key as usize] = down;
                    if down && !was && is_capture_key(key) {
                        if key == 0x1B {
                            cancel = true;
                        } else {
                            captured = Some(key);
                        }
                        break;
                    }
                }
                if captured.is_some() || cancel {
                    runtime.finish_hand_switch_capture(captured).await;
                    was_capturing = false;
                    capture_started = None;
                    let settings = runtime.settings_snapshot().await;
                    was_down = settings
                        .active_hand_switch_keys()
                        .into_iter()
                        .map(key_is_down)
                        .collect();
                    sleep(Duration::from_millis(20)).await;
                    continue;
                }
                let timed_out = capture_started
                    .map(|started| started.elapsed() >= HAND_CAPTURE_TIMEOUT)
                    .unwrap_or(false);
                if timed_out {
                    runtime.finish_hand_switch_capture(None).await;
                    was_capturing = false;
                    capture_started = None;
                }
                sleep(Duration::from_millis(10)).await;
                continue;
            }
            if was_capturing {
                was_capturing = false;
                capture_started = None;
                was_down.clear();
            }

            let settings = runtime.settings_snapshot().await;
            let keys = settings.active_hand_switch_keys();
            let listening = settings.enabled && settings.hand_switch_enabled && !keys.is_empty();
            if !listening {
                was_down.clear();
                sleep(Duration::from_millis(100)).await;
                continue;
            }
            if was_down.len() != keys.len() {
                was_down = vec![false; keys.len()];
            }
            let foreground = is_process_foreground("cs2.exe");
            let mut triggered = false;
            for (index, key) in keys.iter().enumerate() {
                let down = key_is_down(*key);
                if down && !was_down[index] && !triggered && foreground {
                    runtime.on_hand_switch(&app_state).await;
                    triggered = true;
                }
                was_down[index] = down;
            }
            sleep(Duration::from_millis(12)).await;
        }
    });
}

fn is_capture_key(key: u16) -> bool {
    if !(1..=254).contains(&key) {
        return false;
    }
    !matches!(key, 1 | 2 | 3 | 4 | 16 | 17 | 18)
}

#[derive(Clone, Debug, PartialEq)]
struct SwitchEvent {
    style: String,
    gsi_name: String,
}

impl SwitchSoundRuntime {
    pub fn new() -> Arc<Self> {
        let state_root = local_state_dir();
        let sounds_root = ensure_sounds_root(&state_root);
        let settings = load_settings(&state_root);
        Arc::new(Self {
            state_root,
            sounds_root,
            settings: RwLock::new(settings),
            tracker: Mutex::new(SwitchTracker::default()),
            capturing_hand_key: AtomicBool::new(false),
        })
    }

    pub fn sounds_directory(&self) -> &Path {
        &self.sounds_root
    }

    pub fn is_capturing_hand_key(&self) -> bool {
        self.capturing_hand_key.load(Ordering::Acquire)
    }

    pub fn begin_hand_switch_capture(&self) {
        self.capturing_hand_key.store(true, Ordering::Release);
    }

    async fn finish_hand_switch_capture(&self, key: Option<u16>) {
        if let Some(key) = key {
            let mut settings = self.settings.read().await.clone();
            settings.hand_switch_key = key;
            settings.hand_switch_keys.clear();
            settings.hand_switch_enabled = true;
            if let Err(error) = save_settings(&self.state_root, &settings) {
                warn!("failed to save captured hand-switch key: {error}");
            }
            *self.settings.write().await = settings;
            service_log(&format!("hand switch key captured: {key}"));
        }
        self.capturing_hand_key.store(false, Ordering::Release);
    }

    pub async fn settings_snapshot(&self) -> SwitchSoundSettings {
        self.settings.read().await.clone()
    }

    pub async fn apply_settings(
        &self,
        input: SwitchSoundSettings,
    ) -> Result<SwitchSoundSettings, String> {
        let normalized = input.normalized()?;
        save_settings(&self.state_root, &normalized)?;
        {
            let mut settings = self.settings.write().await;
            *settings = normalized.clone();
        }
        if !normalized.enabled {
            let mut tracker = self.tracker.lock().await;
            tracker.reset();
        }
        Ok(normalized)
    }

    pub async fn catalog(&self) -> BTreeMap<String, Vec<String>> {
        scan_styles(&self.sounds_root)
    }

    pub async fn test_play(
        &self,
        app_state: &Arc<AppState>,
        style: &str,
        weapon: &str,
    ) -> Result<PathBuf, String> {
        let style = normalize_style_name(style)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "no switch sound style is selected".to_string())?;
        let path = resolve_audio_file_in(&self.sounds_root, &style, weapon)
            .ok_or_else(|| format!("no audio file found for weapon {weapon} in style {style}"))?;
        if let Some(path_text) = path.to_str() {
            invalidate_audio_cache(path_text);
        }
        app_state.gun_sound_player.stop_all();
        app_state
            .switch_sound_player
            .play(app_state, &path, SWITCH_SOUND_OUTPUT_GAIN)
            .await
            .map_err(|error| format!("failed to play {}: {error}", path.display()))?;
        Ok(path)
    }

    pub async fn observe_gsi(self: &Arc<Self>, app_state: &Arc<AppState>, body: &Body) {
        let settings = self.settings.read().await.clone();
        let round = body.map.as_ref().map(|map| u16::from(map.round));
        let player = body.player.as_ref();
        let eligible = player
            .map(|player| {
                is_eligible_local_player(player, body.provider.as_ref().map(|p| p.steam_id.as_str()))
            })
            .unwrap_or(false);
        let held = player.and_then(held_weapon_gsi_name);
        let event = {
            let mut tracker = self.tracker.lock().await;
            evaluate_switch(&mut tracker, &settings, round, eligible, held)
        };
        let Some(event) = event else {
            return;
        };
        self.play_switch_sound(app_state, &event, "switch sound").await;
    }

    pub async fn on_hand_switch(self: &Arc<Self>, app_state: &Arc<AppState>) {
        let settings = self.settings.read().await.clone();
        let event = {
            let tracker = self.tracker.lock().await;
            evaluate_hand_switch(&tracker, &settings)
        };
        let Some(event) = event else {
            return;
        };
        self.play_switch_sound(app_state, &event, "hand switch sound")
            .await;
    }

    async fn play_switch_sound(
        self: &Arc<Self>,
        app_state: &Arc<AppState>,
        event: &SwitchEvent,
        kind: &'static str,
    ) {
        let Some(path) = resolve_audio_file_in(&self.sounds_root, &event.style, &event.gsi_name)
        else {
            debug!("switch sound style has no matching file: {}", event.gsi_name);
            return;
        };
        service_log(&format!(
            "{kind}: {} style={}",
            event.gsi_name, event.style
        ));
        app_state.gun_sound_player.stop_all();
        let playback_state = Arc::clone(app_state);
        tokio::spawn(async move {
            if let Err(error) = playback_state
                .switch_sound_player
                .play(&playback_state, &path, SWITCH_SOUND_OUTPUT_GAIN)
                .await
            {
                warn!("failed to play {kind} {}: {error}", path.display());
            }
        });
    }
}

fn ensure_sounds_root(state_root: &Path) -> PathBuf {
    let root = state_root.join(SWITCH_SOUNDS_DIR_NAME);
    if let Err(error) = fs::create_dir_all(&root) {
        warn!("failed to create {}: {error}", root.display());
    }
    root
}

fn load_settings(state_root: &Path) -> SwitchSoundSettings {
    let path = state_root.join(SETTINGS_FILE_NAME);
    match fs::read_to_string(&path) {
        Ok(contents) => match serde_json::from_str::<SwitchSoundSettings>(&contents) {
            Ok(mut settings) => {
                settings.style = normalize_style_name(&settings.style)
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                if settings.hand_switch_key > 0xFE || matches!(settings.hand_switch_key, 1 | 2 | 4) {
                    settings.hand_switch_key = DEFAULT_HAND_SWITCH_KEY;
                }
                let mut keys = Vec::new();
                for key in settings.hand_switch_keys {
                    if is_hand_key_supported(key) && !keys.contains(&key) {
                        keys.push(key);
                        if keys.len() >= 16 {
                            break;
                        }
                    }
                }
                settings.hand_switch_keys = keys;
                settings
            }
            Err(error) => {
                warn!("failed to parse {}: {error}", path.display());
                SwitchSoundSettings::default()
            }
        },
        Err(_) => SwitchSoundSettings::default(),
    }
}

fn save_settings(state_root: &Path, settings: &SwitchSoundSettings) -> Result<(), String> {
    fs::create_dir_all(state_root).map_err(|error| format!("create state dir failed: {error}"))?;
    let path = state_root.join(SETTINGS_FILE_NAME);
    let json = serde_json::to_string_pretty(settings)
        .map_err(|error| format!("serialize switch sound settings failed: {error}"))?;
    fs::write(&path, json).map_err(|error| format!("write {} failed: {error}", path.display()))
}

fn scan_styles(sounds_root: &Path) -> BTreeMap<String, Vec<String>> {
    let mut styles = BTreeMap::new();
    let Ok(entries) = fs::read_dir(sounds_root) else {
        return styles;
    };
    for entry in entries.flatten() {
        let style_dir = entry.path();
        if !style_dir.is_dir() {
            continue;
        }
        let Some(style_name) = style_dir.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let Ok(files) = fs::read_dir(&style_dir) else {
            continue;
        };
        let mut weapons = Vec::new();
        for file in files.flatten() {
            let path = file.path();
            if !path.is_file() {
                continue;
            }
            let Some(extension) = path.extension().and_then(|value| value.to_str()) else {
                continue;
            };
            if !is_supported_audio_extension(extension) {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|value| value.to_str()) else {
                continue;
            };
            if let Some(path_text) = path.to_str() {
                invalidate_audio_cache(path_text);
            }
            weapons.push(stem.to_string());
        }
        if weapons.is_empty() {
            continue;
        }
        weapons.sort_by_key(|weapon| weapon.to_lowercase());
        weapons.dedup();
        styles.insert(style_name.to_string(), weapons);
    }
    styles
}

fn resolve_audio_file_in(sounds_root: &Path, style: &str, weapon: &str) -> Option<PathBuf> {
    let style_dir = sounds_root.join(style);
    let lower = weapon.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return find_common_audio(&style_dir);
    }

    let mut candidates = Vec::new();
    candidates.push(lower.clone());
    let base = lower.strip_prefix("weapon_").unwrap_or(&lower);
    if base != lower {
        candidates.push(base.to_string());
    }
    for alias in match base {
        "knife_t" => vec!["knife"],
        "usp_silencer" => vec!["usp"],
        "m4a1_silencer" => vec!["m4a1"],
        _ => Vec::new(),
    } {
        candidates.push(alias.to_string());
    }
    candidates.push("common".to_string());
    candidates.dedup();

    for candidate in candidates {
        for extension in AUDIO_EXTENSIONS {
            let path = style_dir.join(format!("{candidate}.{extension}"));
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

fn find_common_audio(style_dir: &Path) -> Option<PathBuf> {
    AUDIO_EXTENSIONS
        .iter()
        .map(|extension| style_dir.join(format!("common.{extension}")))
        .find(|path| path.is_file())
}

fn evaluate_switch(
    tracker: &mut SwitchTracker,
    settings: &SwitchSoundSettings,
    round: Option<u16>,
    eligible: bool,
    held: Option<String>,
) -> Option<SwitchEvent> {
    tracker.player_eligible = eligible;
    if !eligible {
        tracker.reset();
        return None;
    }
    if let Some(round) = round {
        if tracker.last_round != Some(round) {
            tracker.reset();
            tracker.last_round = Some(round);
            tracker.last_held = held;
            return None;
        }
    }
    let Some(held) = held else {
        tracker.last_held = None;
        return None;
    };
    let previous = tracker.last_held.replace(held.clone());
    let Some(previous) = previous else {
        return None;
    };
    if previous == held {
        return None;
    }
    let Some(style) = settings.active_style() else {
        return None;
    };
    Some(SwitchEvent {
        style: style.to_string(),
        gsi_name: held,
    })
}

fn evaluate_hand_switch(
    tracker: &SwitchTracker,
    settings: &SwitchSoundSettings,
) -> Option<SwitchEvent> {
    if !settings.enabled || !settings.hand_switch_enabled || !tracker.player_eligible {
        return None;
    }
    let style = settings.active_style()?;
    let held = tracker.last_held.clone()?;
    Some(SwitchEvent {
        style: style.to_string(),
        gsi_name: held,
    })
}

fn collect_cfg_files(path: Option<&str>) -> Result<Vec<PathBuf>, String> {
    let mut roots = Vec::new();
    if let Some(path) = path {
        let candidate = PathBuf::from(path);
        if candidate.is_file() {
            return Ok(vec![candidate]);
        }
        if candidate.is_dir() {
            roots.push(candidate);
        } else {
            return Err(format!("cfg path not found: {}", candidate.display()));
        }
    } else {
        let root = detect_cs2_root()
            .ok_or_else(|| "CS2 installation was not found; choose a cfg file manually".to_string())?;
        let cfg_dir = root.join("game").join("csgo").join("cfg");
        if !cfg_dir.is_dir() {
            return Err(format!("CS2 cfg folder not found: {}", cfg_dir.display()));
        }
        roots.push(cfg_dir);
    }

    let mut files = Vec::new();
    for root in roots {
        collect_cfg_files_in(&root, &mut files, 0);
    }
    files.sort();
    files.dedup();
    Ok(files)
}

fn collect_cfg_files_in(dir: &Path, files: &mut Vec<PathBuf>, depth: usize) {
    if depth > 3 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            let is_cfg = path
                .extension()
                .and_then(|extension| extension.to_str())
                .map(|extension| extension.eq_ignore_ascii_case("cfg"))
                .unwrap_or(false);
            if is_cfg {
                files.push(path);
            }
        } else if path.is_dir() {
            collect_cfg_files_in(&path, files, depth + 1);
        }
    }
}

fn split_top_level_commands(line: &str) -> Vec<String> {
    let mut commands = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if let Some(active_quote) = quote {
            current.push(ch);
            if ch == active_quote {
                quote = None;
            } else if ch == '\\' {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
            current.push(ch);
        } else if ch == '/' && chars.peek() == Some(&'/') {
            break;
        } else if ch == ';' {
            if !current.trim().is_empty() {
                commands.push(current.trim().to_string());
            }
            current.clear();
        } else {
            current.push(ch);
        }
    }
    if !current.trim().is_empty() {
        commands.push(current.trim().to_string());
    }
    commands
}

fn tokenize_command(command: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut chars = command.chars();
    while let Some(ch) = chars.next() {
        if let Some(active_quote) = quote {
            if ch == active_quote {
                quote = None;
            } else if ch == '\\' {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            } else {
                current.push(ch);
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch.is_whitespace() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn action_is_hand_switch(
    action: &str,
    aliases: &HashMap<String, String>,
    depth: usize,
) -> bool {
    if depth > 5 {
        return false;
    }
    for part in action.split(';') {
        let tokens = part
            .split_whitespace()
            .map(|token| token.trim_matches('"').trim_matches('\'').to_ascii_lowercase())
            .filter(|token| !token.is_empty())
            .collect::<Vec<_>>();
        let Some(head) = tokens.first() else {
            continue;
        };
        match head.as_str() {
            "switchhands" | "cl_righthand" => return true,
            "toggle" | "bindtoggle" => {
                if tokens[1..].iter().any(|token| token == "cl_righthand") {
                    return true;
                }
            }
            _ => {
                if let Some(expanded) = aliases.get(head) {
                    if action_is_hand_switch(expanded, aliases, depth + 1) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn extract_hand_switch_keys(content: &str) -> Vec<u16> {
    let mut aliases = HashMap::new();
    let mut bindings = Vec::new();
    for raw_line in content.lines() {
        let line = raw_line.trim_start_matches('\u{feff}');
        for command in split_top_level_commands(line) {
            let tokens = tokenize_command(&command);
            if tokens.is_empty() {
                continue;
            }
            let head = tokens[0].to_ascii_lowercase();
            if head == "alias" && tokens.len() >= 3 {
                aliases.insert(tokens[1].to_ascii_lowercase(), tokens[2..].join(" "));
            } else if head == "bind" && tokens.len() >= 3 {
                bindings.push((tokens[1].clone(), tokens[2..].join(" ")));
            } else if head == "bindtoggle" && tokens.len() >= 3 {
                bindings.push((tokens[1].clone(), format!("bindtoggle {}", tokens[2..].join(" "))));
            }
        }
    }

    let mut keys = Vec::new();
    for (key_name, action) in bindings {
        if !action_is_hand_switch(&action, &aliases, 0) {
            continue;
        }
        let Some(key) = key_name_to_vk(&key_name) else {
            continue;
        };
        if is_hand_key_supported(key) && !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

fn key_name_to_vk(name: &str) -> Option<u16> {
    let normalized = name
        .trim()
        .trim_matches('"')
        .trim_matches('\'')
        .to_ascii_lowercase();
    if normalized.is_empty() {
        return None;
    }
    if normalized.len() == 1 {
        let ch = normalized.chars().next()?;
        if ch.is_ascii_alphabetic() {
            return Some(ch.to_ascii_uppercase() as u16);
        }
        if ch.is_ascii_digit() {
            return Some(ch as u16);
        }
    }
    match normalized.as_str() {
        "mouse4" => Some(5),
        "mouse5" => Some(6),
        "space" => Some(0x20),
        "tab" => Some(0x09),
        "enter" => Some(0x0D),
        "escape" | "esc" => Some(0x1B),
        "backspace" => Some(0x08),
        "ins" | "insert" => Some(0x2D),
        "del" | "delete" => Some(0x2E),
        "home" => Some(0x24),
        "end" => Some(0x23),
        "pgup" | "pageup" => Some(0x21),
        "pgdn" | "pagedown" => Some(0x22),
        "capslock" => Some(0x14),
        "numlock" => Some(0x90),
        "scrolllock" => Some(0x91),
        "pause" => Some(0x13),
        "printscreen" => Some(0x2C),
        "uparrow" | "up" => Some(0x26),
        "downarrow" | "down" => Some(0x28),
        "leftarrow" | "left" => Some(0x25),
        "rightarrow" | "right" => Some(0x27),
        "shift" => Some(0x10),
        "ctrl" | "control" => Some(0x11),
        "alt" => Some(0x12),
        "lshift" => Some(0xA0),
        "rshift" => Some(0xA1),
        "lctrl" => Some(0xA2),
        "rctrl" => Some(0xA3),
        "lalt" => Some(0xA4),
        "ralt" => Some(0xA5),
        "win" | "lwin" => Some(0x5B),
        "rwin" => Some(0x5C),
        "semicolon" => Some(0xBA),
        "apostrophe" => Some(0xDE),
        "comma" => Some(0xBC),
        "period" => Some(0xBE),
        "slash" => Some(0xBF),
        "backslash" => Some(0xDC),
        "bracketleft" => Some(0xDB),
        "bracketright" => Some(0xDD),
        "grave" => Some(0xC0),
        "minus" => Some(0xBD),
        "equal" => Some(0xBB),
        "kp_slash" => Some(0x6F),
        "kp_multiply" => Some(0x6A),
        "kp_minus" => Some(0x6D),
        "kp_plus" => Some(0x6B),
        "kp_enter" => Some(0x0D),
        "kp_period" | "kp_del" => Some(0x6E),
        _ => {
            if let Some(rest) = normalized.strip_prefix("kp_") {
                if let Ok(digit) = rest.parse::<u16>() {
                    if digit <= 9 {
                        return Some(0x60 + digit);
                    }
                }
            }
            if let Some(rest) = normalized.strip_prefix('f') {
                if let Ok(number) = rest.parse::<u16>() {
                    if (1..=24).contains(&number) {
                        return Some(0x70 + number - 1);
                    }
                }
            }
            None
        }
    }
}

#[derive(Serialize)]
pub struct SwitchSoundSettingsResponse {
    pub settings: SwitchSoundSettings,
    pub styles: BTreeMap<String, Vec<String>>,
    pub directory: String,
    pub capturing_hand_key: bool,
}

#[derive(Serialize)]
pub struct HandSwitchCaptureResponse {
    pub capturing: bool,
}

#[derive(Default, Deserialize)]
pub struct ImportCfgRequest {
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Serialize)]
pub struct ImportCfgResponse {
    pub imported: bool,
    pub keys: Vec<u16>,
    pub files_scanned: usize,
}

pub async fn import_hand_switch_cfg(
    State(app_state): State<Arc<AppState>>,
    Json(request): Json<ImportCfgRequest>,
) -> Result<Json<ImportCfgResponse>, (StatusCode, String)> {
    let path = request
        .path
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty());
    let files = collect_cfg_files(path).map_err(|error| (StatusCode::BAD_REQUEST, error))?;
    if files.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "no .cfg files were found".to_string(),
        ));
    }

    let mut keys = Vec::new();
    let mut files_scanned = 0usize;
    for file in &files {
        let Ok(content) = fs::read_to_string(file) else {
            continue;
        };
        files_scanned += 1;
        for key in extract_hand_switch_keys(&content) {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    if keys.is_empty() {
        return Ok(Json(ImportCfgResponse {
            imported: false,
            keys,
            files_scanned,
        }));
    }

    let mut settings = app_state.switch_sound.settings_snapshot().await;
    settings.hand_switch_keys = keys.clone();
    settings.hand_switch_key = keys[0];
    settings.hand_switch_enabled = true;
    app_state
        .switch_sound
        .apply_settings(settings)
        .await
        .map_err(|error| (StatusCode::BAD_REQUEST, error))?;
    service_log(&format!(
        "hand switch cfg imported: {} key(s) from {files_scanned} file(s)",
        keys.len()
    ));
    Ok(Json(ImportCfgResponse {
        imported: true,
        keys,
        files_scanned,
    }))
}

#[derive(Deserialize)]
pub struct SwitchSoundTestRequest {
    pub style: String,
    pub weapon: String,
}

#[derive(Serialize)]
pub struct SwitchSoundTestResponse {
    pub played: bool,
    pub file: String,
}

async fn snapshot(app_state: &Arc<AppState>) -> SwitchSoundSettingsResponse {
    let runtime = &app_state.switch_sound;
    SwitchSoundSettingsResponse {
        settings: runtime.settings_snapshot().await,
        styles: runtime.catalog().await,
        directory: runtime.sounds_directory().to_string_lossy().to_string(),
        capturing_hand_key: runtime.is_capturing_hand_key(),
    }
}

pub async fn start_hand_switch_capture(
    State(app_state): State<Arc<AppState>>,
) -> Json<HandSwitchCaptureResponse> {
    app_state.switch_sound.begin_hand_switch_capture();
    service_log("hand switch key capture started");
    Json(HandSwitchCaptureResponse { capturing: true })
}

pub async fn switch_sound_settings(
    State(app_state): State<Arc<AppState>>,
) -> Json<SwitchSoundSettingsResponse> {
    Json(snapshot(&app_state).await)
}

pub async fn set_switch_sound_settings(
    State(app_state): State<Arc<AppState>>,
    Json(request): Json<SwitchSoundSettings>,
) -> Result<Json<SwitchSoundSettingsResponse>, (StatusCode, String)> {
    app_state
        .switch_sound
        .apply_settings(request)
        .await
        .map_err(|error| (StatusCode::BAD_REQUEST, error))?;
    Ok(Json(snapshot(&app_state).await))
}

pub async fn test_switch_sound(
    State(app_state): State<Arc<AppState>>,
    Json(request): Json<SwitchSoundTestRequest>,
) -> Result<Json<SwitchSoundTestResponse>, (StatusCode, String)> {
    let path = app_state
        .switch_sound
        .test_play(&app_state, request.style.trim(), request.weapon.trim())
        .await
        .map_err(|error| (StatusCode::BAD_REQUEST, error))?;
    Ok(Json(SwitchSoundTestResponse {
        played: true,
        file: path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "killconfirm-switch-{label}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn settings(style: &str) -> SwitchSoundSettings {
        SwitchSoundSettings {
            enabled: true,
            style: style.to_string(),
            ..SwitchSoundSettings::default()
        }
    }

    #[test]
    fn first_packet_is_a_baseline_and_weapon_change_emits_event() {
        let mut tracker = SwitchTracker::default();
        let settings = settings("default");
        assert!(evaluate_switch(&mut tracker, &settings, Some(1), true, Some("weapon_ak47".into())).is_none());
        let event = evaluate_switch(&mut tracker, &settings, Some(1), true, Some("weapon_awp".into())).unwrap();
        assert_eq!(event.gsi_name, "weapon_awp");
        assert_eq!(event.style, "default");
        assert!(evaluate_switch(&mut tracker, &settings, Some(1), true, Some("weapon_awp".into())).is_none());
    }

    #[test]
    fn round_change_death_and_disabled_style_do_not_emit() {
        let mut tracker = SwitchTracker::default();
        let settings = settings("default");
        assert!(evaluate_switch(&mut tracker, &settings, Some(1), true, Some("weapon_ak47".into())).is_none());
        assert!(evaluate_switch(&mut tracker, &settings, Some(2), true, Some("weapon_awp".into())).is_none());
        assert!(evaluate_switch(&mut tracker, &settings, Some(2), false, Some("weapon_knife".into())).is_none());
        assert!(evaluate_switch(&mut tracker, &settings, Some(2), true, Some("weapon_knife".into())).is_none());
        assert!(evaluate_switch(&mut tracker, &settings, Some(2), true, Some("weapon_deagle".into())).is_some());
        let disabled = SwitchSoundSettings {
            enabled: true,
            style: String::new(),
            ..SwitchSoundSettings::default()
        };
        assert!(evaluate_switch(&mut tracker, &disabled, Some(2), true, Some("weapon_ak47".into())).is_none());
    }

    #[test]
    fn hand_switch_uses_the_last_held_weapon_only_while_alive() {
        let mut tracker = SwitchTracker::default();
        let settings = settings("default");
        assert!(evaluate_hand_switch(&tracker, &settings).is_none());
        assert!(
            evaluate_switch(
                &mut tracker,
                &settings,
                Some(1),
                true,
                Some("weapon_ak47".into())
            )
            .is_none()
        );
        let event = evaluate_hand_switch(&tracker, &settings).unwrap();
        assert_eq!(event.gsi_name, "weapon_ak47");
        let hand_disabled = SwitchSoundSettings {
            hand_switch_enabled: false,
            ..settings.clone()
        };
        assert!(evaluate_hand_switch(&tracker, &hand_disabled).is_none());
        let _ = evaluate_switch(&mut tracker, &settings, Some(1), false, None);
        assert!(evaluate_hand_switch(&tracker, &settings).is_none());
    }

    #[test]
    fn hand_switch_key_is_sanitized_and_defaults_to_h() {
        let defaults = SwitchSoundSettings::default();
        assert_eq!(defaults.hand_switch_key, 0x48);
        assert!(defaults.hand_switch_enabled);
        let normalized = SwitchSoundSettings {
            hand_switch_key: 9999,
            ..SwitchSoundSettings::default()
        }
        .normalized()
        .unwrap();
        assert_eq!(normalized.hand_switch_key, 0x48);
    }

    #[test]
    fn cfg_import_collects_every_hand_switch_binding() {
        let content = r#"
// hand switch binds
bind "h" "switchhands"
bind "mouse4" "toggle cl_righthand 0 1"
bindtoggle "q" "cl_righthand"
alias "swap_hands" "toggle cl_righthand 0 1"
bind "v" "swap_hands"
bind "g" "+lookatweapon"
bind "f" "switchhands"; bind "x" "toggle cl_righthand 1 0"
alias "hand_chain" "swap_hands"
bind "b" "hand_chain"
"#;
        let keys = extract_hand_switch_keys(content);
        assert_eq!(keys, vec![0x48, 5, 0x51, 0x56, 0x46, 0x58, 0x42]);
    }

    #[test]
    fn cfg_import_ignores_comments_and_unrelated_commands() {
        let content = r#"
// bind "h" "switchhands"
bind "g" "+lookatweapon"
bind "t" "say switchhands"
bind "z" "toggle cl_prefer_lefthanded"
"#;
        assert!(extract_hand_switch_keys(content).is_empty());
    }

    #[test]
    fn multiple_hand_switch_keys_are_sanitized_and_used() {
        let settings = SwitchSoundSettings {
            hand_switch_key: 0x48,
            hand_switch_keys: vec![0x48, 0x48, 5, 4, 999, 0xA4],
            ..SwitchSoundSettings::default()
        }
        .normalized()
        .unwrap();
        assert_eq!(settings.hand_switch_keys, vec![0x48, 5, 0xA4]);
        assert_eq!(settings.active_hand_switch_keys(), vec![0x48, 5, 0xA4]);
        let manual = SwitchSoundSettings {
            hand_switch_key: 0x58,
            hand_switch_keys: Vec::new(),
            ..SwitchSoundSettings::default()
        };
        assert_eq!(manual.active_hand_switch_keys(), vec![0x58]);
    }

    #[test]
    fn cfg_key_names_include_control_keys() {
        assert_eq!(key_name_to_vk("lalt"), Some(0xA4));
        assert_eq!(key_name_to_vk("ralt"), Some(0xA5));
        assert_eq!(key_name_to_vk("lctrl"), Some(0xA2));
        assert_eq!(key_name_to_vk("mouse5"), Some(6));
        assert_eq!(key_name_to_vk("kp_7"), Some(0x67));
    }

    #[test]
    fn key_capture_ignores_primary_mouse_buttons_and_generic_modifiers() {
        for ignored in [1, 2, 3, 4, 16, 17, 18] {
            assert!(!is_capture_key(ignored), "vk {ignored}");
        }
        for accepted in [
            0x1B, 0x20, 0x41, 0x48, 0x70, 5, 6, 91, 92, 0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5,
        ] {
            assert!(is_capture_key(accepted), "vk {accepted}");
        }
    }

    #[test]
    fn resolves_exact_alias_and_common_files() {
        let root = temp_root("resolve");
        let style = root.join("default");
        fs::create_dir_all(&style).unwrap();
        fs::write(style.join("common.wav"), b"x").unwrap();
        assert_eq!(
            resolve_audio_file_in(&root, "default", "weapon_ak47").unwrap().file_name().unwrap(),
            "common.wav"
        );
        fs::write(style.join("knife.wav"), b"x").unwrap();
        assert_eq!(
            resolve_audio_file_in(&root, "default", "weapon_knife_t").unwrap().file_name().unwrap(),
            "knife.wav"
        );
        fs::write(style.join("ak47.mp3"), b"x").unwrap();
        assert_eq!(
            resolve_audio_file_in(&root, "default", "weapon_ak47").unwrap().file_name().unwrap(),
            "ak47.mp3"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn catalog_lists_styles_and_weapon_stems() {
        let root = temp_root("catalog");
        fs::create_dir_all(root.join("my-style")).unwrap();
        fs::write(root.join("my-style").join("ak47.wav"), b"x").unwrap();
        fs::write(root.join("my-style").join("awp.ogg"), b"x").unwrap();
        fs::write(root.join("my-style").join("readme.txt"), b"x").unwrap();
        fs::create_dir_all(root.join("empty")).unwrap();
        let catalog = scan_styles(&root);
        assert_eq!(catalog.get("my-style").unwrap(), &vec!["ak47".to_string(), "awp".to_string()]);
        assert!(!catalog.contains_key("empty"));
        let _ = fs::remove_dir_all(&root);
    }
}

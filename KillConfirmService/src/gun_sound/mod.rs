// SPDX-License-Identifier: AGPL-3.0-or-later
// Gunshot profiles and ducking playback adapted from cs2-customizer
// (GPL-3.0-or-later): https://github.com/gufan0000/cs2-customizer

pub mod api;
mod ducker;
pub mod profiles;
pub mod settings;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex, RwLock as StdRwLock};
use std::time::{Duration, Instant};

use gsi_cs2::Body;
use gsi_cs2::player::{Activity, Player};
use gsi_cs2::weapon::WeaponState;
use tokio::sync::{Mutex, RwLock};
use tokio::time::sleep;
use tracing::{debug, warn};

use crate::soundpack::sound::{invalidate_audio_cache, read_audio_bytes};
use crate::util::input::{is_process_foreground, key_is_down};
use crate::util::logging::{local_state_dir, service_log};
use crate::util::state::AppState;

use ducker::GunAudioDucker;
use profiles::{
    DuckPlan, GunProfile, build_duck_plan, find_profile, is_burst, profile_for_gsi_name,
};
use settings::{
    GunSoundSettings, ensure_sounds_root, list_audio_files, load_settings, normalize_style_name,
    save_settings, scan_style_catalog,
};

const GUN_SOUNDS_DIR_NAME: &str = "GunSounds";
const DUCK_STATE_FILE_NAME: &str = "gun-sound-duck-state.json";
const GUN_SOUND_OUTPUT_GAIN: f32 = 1.0;
const VK_LBUTTON: u16 = 0x01;

pub struct GunSoundRuntime {
    state_root: PathBuf,
    sounds_root: PathBuf,
    settings: RwLock<GunSoundSettings>,
    tracker: Mutex<GunTracker>,
    ducker: GunAudioDucker,
    file_cache: StdRwLock<HashMap<String, Vec<PathBuf>>>,
    variant_seq: StdMutex<HashMap<String, usize>>,
    prewarmed: StdMutex<HashSet<String>>,
}

#[derive(Default)]
struct GunTracker {
    player_eligible: bool,
    held_gun: Option<&'static GunProfile>,
    last_round: Option<u16>,
    last_fire: HashMap<&'static str, Instant>,
}

#[derive(Clone)]
struct HeldGun {
    profile: &'static GunProfile,
}

struct ShotDecision {
    gun: &'static str,
    style: String,
    plan: DuckPlan,
}

pub fn spawn_fire_watcher(app_state: Arc<AppState>) {
    tokio::spawn(async move {
        let mut was_down = false;
        loop {
            if app_state.shutdown_tx.receiver_count() == 0 {
                break;
            }
            let down = key_is_down(VK_LBUTTON) && is_process_foreground("cs2.exe");
            if down {
                if !was_down {
                    service_log("fire input: left button pressed");
                }
                app_state
                    .gun_sound
                    .on_fire_button(&app_state, !was_down)
                    .await;
            }
            was_down = down;
            sleep(Duration::from_millis(5)).await;
        }
    });
}

impl GunSoundRuntime {
    pub fn new() -> Arc<Self> {
        let state_root = local_state_dir();
        let sounds_root = match ensure_sounds_root(&state_root) {
            Ok(root) => root,
            Err(error) => {
                warn!("{error}");
                state_root.join(GUN_SOUNDS_DIR_NAME)
            }
        };
        let settings = load_settings(&state_root);
        let ducker = GunAudioDucker::new(state_root.join(DUCK_STATE_FILE_NAME));
        Arc::new(Self {
            state_root,
            sounds_root,
            settings: RwLock::new(settings),
            tracker: Mutex::new(GunTracker::default()),
            ducker,
            file_cache: StdRwLock::new(HashMap::new()),
            variant_seq: StdMutex::new(HashMap::new()),
            prewarmed: StdMutex::new(HashSet::new()),
        })
    }

    pub fn sounds_directory(&self) -> &Path {
        &self.sounds_root
    }

    pub fn ducking_available(&self) -> bool {
        self.ducker.available()
    }

    pub async fn settings_snapshot(&self) -> GunSoundSettings {
        self.settings.read().await.clone()
    }

    pub async fn apply_settings(
        &self,
        input: GunSoundSettings,
    ) -> std::result::Result<GunSoundSettings, String> {
        let normalized = input.normalized()?;
        save_settings(&self.state_root, &normalized)?;
        let was_enabled = {
            let mut settings = self.settings.write().await;
            let was_enabled = settings.enabled;
            *settings = normalized.clone();
            was_enabled
        };
        if !normalized.enabled {
            if was_enabled {
                debug!("gunshot replacement disabled");
            }
            let mut tracker = self.tracker.lock().await;
            tracker.player_eligible = false;
            tracker.held_gun = None;
            tracker.last_fire.clear();
            drop(tracker);
            self.ducker.restore_now();
        }
        self.clear_catalog_cache();
        Ok(normalized)
    }

    pub async fn catalog(&self) -> BTreeMap<String, Vec<String>> {
        self.clear_catalog_cache();
        scan_style_catalog(&self.state_root)
    }

    fn clear_catalog_cache(&self) {
        if let Ok(mut cache) = self.file_cache.write() {
            for files in cache.values() {
                for path in files {
                    if let Some(path_text) = path.to_str() {
                        invalidate_audio_cache(path_text);
                    }
                }
            }
            cache.clear();
        }
        if let Ok(mut prewarmed) = self.prewarmed.lock() {
            prewarmed.clear();
        }
        if let Ok(mut seq) = self.variant_seq.lock() {
            seq.clear();
        }
    }

    pub async fn test_play(
        &self,
        app_state: &Arc<AppState>,
        gun: &str,
        style: &str,
    ) -> std::result::Result<PathBuf, String> {
        let profile = find_profile(gun).ok_or_else(|| format!("unknown weapon: {gun}"))?;
        let style = normalize_style_name(style)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "no replacement style is selected".to_string())?;
        let files = self.resolve_variants(profile.id, &style);
        if files.is_empty() {
            return Err(format!(
                "no audio files found for {}/{}",
                profile.id, style
            ));
        }
        let path = self
            .pick_variant(profile.id, &style)
            .unwrap_or_else(|| files[0].clone());
        app_state
            .gun_sound_player
            .play(app_state, &path, GUN_SOUND_OUTPUT_GAIN)
            .await
            .map_err(|error| format!("failed to play {}: {error}", path.display()))?;
        Ok(path)
    }

    pub async fn observe_gsi(&self, body: &Body) {
        let settings = self.settings.read().await.clone();
        let round = body.map.as_ref().map(|map| u16::from(map.round));
        let player = body.player.as_ref();
        let eligible = player
            .map(|player| {
                is_eligible_local_player(
                    player,
                    body.provider.as_ref().map(|provider| provider.steam_id.as_str()),
                )
            })
            .unwrap_or(false);
        let held = player.and_then(active_gun_input);

        if settings.enabled && eligible {
            if let Some(held) = held.as_ref() {
                if let Some(style) = settings.style_for(held.profile.id) {
                    self.ducker.prewarm();
                    self.prewarm_audio(held.profile, style);
                }
            }
        }

        let mut tracker = self.tracker.lock().await;
        if let Some(round) = round {
            if tracker.last_round != Some(round) {
                tracker.last_round = Some(round);
                tracker.last_fire.clear();
            }
        }
        tracker.player_eligible = eligible;
        tracker.held_gun = if eligible {
            held.as_ref().map(|held| held.profile)
        } else {
            None
        };
    }

    pub async fn on_fire_button(self: &Arc<Self>, app_state: &Arc<AppState>, just_pressed: bool) {
        let settings = self.settings.read().await.clone();
        if !settings.enabled {
            return;
        }
        let decision = {
            let mut tracker = self.tracker.lock().await;
            evaluate_fire(&mut tracker, &settings, Instant::now(), just_pressed)
        };
        let Some(decision) = decision else {
            if just_pressed {
                let tracker = self.tracker.lock().await;
                service_log(&format!(
                    "fire input ignored: enabled={} eligible={} held={:?}",
                    settings.enabled,
                    tracker.player_eligible,
                    tracker.held_gun.map(|profile| profile.id)
                ));
            }
            return;
        };
        let Some(path) = self.pick_variant(decision.gun, &decision.style) else {
            debug!(
                "gunshot style has no playable files: {}/{}",
                decision.gun, decision.style
            );
            return;
        };

        let _ = self.ducker.duck(decision.plan);
        service_log(&format!(
            "gunshot replacement: {} style={} burst={} trigger={}",
            decision.gun,
            decision.style,
            decision.plan.is_burst,
            if just_pressed { "press" } else { "hold" }
        ));

        let runtime = Arc::clone(self);
        let playback_state = Arc::clone(app_state);
        tokio::spawn(async move {
            if let Err(error) = playback_state
                .gun_sound_player
                .play(&playback_state, &path, GUN_SOUND_OUTPUT_GAIN)
                .await
            {
                warn!(
                    "failed to play replacement gun sound {}: {error}",
                    path.display()
                );
                runtime.ducker.restore_now();
            }
        });
    }

    fn resolve_variants(&self, gun: &str, style: &str) -> Vec<PathBuf> {
        let key = format!("{gun}/{style}");
        if let Ok(cache) = self.file_cache.read() {
            if let Some(files) = cache.get(&key) {
                return files.clone();
            }
        }
        let Some(profile) = find_profile(gun) else {
            return Vec::new();
        };
        let Ok(Some(style)) = normalize_style_name(style) else {
            return Vec::new();
        };
        let files = list_audio_files(&self.sounds_root.join(profile.id).join(style));
        if let Ok(mut cache) = self.file_cache.write() {
            cache.insert(key, files.clone());
        }
        files
    }

    fn pick_variant(&self, gun: &str, style: &str) -> Option<PathBuf> {
        let files = self.resolve_variants(gun, style);
        if files.is_empty() {
            return None;
        }
        let key = format!("{gun}/{style}");
        let mut sequence = self.variant_seq.lock().ok()?;
        let index = match sequence.get(&key).copied() {
            None => 0,
            Some(previous) => (previous + 1) % files.len(),
        };
        sequence.insert(key, index);
        files.get(index).cloned()
    }

    fn prewarm_audio(&self, profile: &'static GunProfile, style: &str) {
        let files = self.resolve_variants(profile.id, style);
        if files.is_empty() {
            return;
        }
        for path in files {
            let cache_key = path.to_string_lossy().to_lowercase();
            let should_prewarm = self
                .prewarmed
                .lock()
                .map(|mut prewarmed| prewarmed.insert(cache_key))
                .unwrap_or(false);
            if !should_prewarm {
                continue;
            }
            tokio::spawn(async move {
                if let Some(path_text) = path.to_str() {
                    let _ = read_audio_bytes(path_text).await;
                }
            });
        }
    }

    pub fn shutdown(&self) {
        self.ducker.shutdown();
    }
}

fn active_gun_input(player: &Player) -> Option<HeldGun> {
    let (_, weapon) = player
        .weapons
        .iter()
        .find(|(_, weapon)| matches!(weapon.state, WeaponState::Active))?;
    let weapon_name = serde_json::to_value(&weapon.name).ok()?;
    let gsi_name = weapon_name.as_str()?;
    let profile = profile_for_gsi_name(gsi_name)?;
    Some(HeldGun { profile })
}

pub(crate) fn held_weapon_gsi_name(player: &Player) -> Option<String> {
    let mut reloading = None;
    for weapon in player.weapons.values() {
        let Some(weapon_name) = serde_json::to_value(&weapon.name)
            .ok()
            .and_then(|value| value.as_str().map(str::to_string))
        else {
            continue;
        };
        match weapon.state {
            WeaponState::Active => return Some(weapon_name),
            WeaponState::Reloading if reloading.is_none() => reloading = Some(weapon_name),
            _ => {}
        }
    }
    reloading
}

pub(crate) fn is_eligible_local_player(player: &Player, provider_steamid: Option<&str>) -> bool {
    let Some(state) = player.state.as_ref() else {
        return false;
    };
    if state.health == 0 || !matches!(player.activity, Some(Activity::Playing)) {
        return false;
    }
    if player
        .spectarget
        .as_deref()
        .is_some_and(|target| !target.is_empty())
    {
        return false;
    }
    if let (Some(provider), Some(player_steam)) = (
        provider_steamid.filter(|value| !value.is_empty()),
        player.steam_id.as_deref().filter(|value| !value.is_empty()),
    ) {
        if provider != player_steam {
            return false;
        }
    }
    true
}

fn evaluate_fire(
    tracker: &mut GunTracker,
    settings: &GunSoundSettings,
    now: Instant,
    just_pressed: bool,
) -> Option<ShotDecision> {
    if !tracker.player_eligible {
        return None;
    }
    let profile = tracker.held_gun?;
    let style = settings.style_for(profile.id)?;
    let elapsed = tracker
        .last_fire
        .get(profile.id)
        .map(|last| now.saturating_duration_since(*last));

    if just_pressed {
        if let Some(elapsed) = elapsed {
            if elapsed.as_secs_f32() <= profile.min_fire_interval() {
                return None;
            }
        }
    } else if !profile.automatic {
        return None;
    } else if let Some(elapsed) = elapsed {
        if elapsed.as_secs_f32() < profile.fire_period * 0.95 {
            return None;
        }
    }

    let shot_interval = elapsed.map(|duration| duration.as_secs_f32());
    let burst = is_burst(profile, shot_interval);
    let plan = build_duck_plan(
        profile,
        settings.duck_ratio,
        settings.duck_release_ms,
        burst,
    );
    tracker.last_fire.insert(profile.id, now);
    Some(ShotDecision {
        gun: profile.id,
        style: style.to_string(),
        plan,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gun_sound::profiles::PROFILES;

    fn settings(gun_id: &str) -> GunSoundSettings {
        let mut settings = GunSoundSettings {
            enabled: true,
            ..GunSoundSettings::default()
        };
        settings
            .weapon_styles
            .insert(gun_id.to_string(), "test".to_string());
        settings
    }

    fn tracker_for(gun_id: &str) -> GunTracker {
        GunTracker {
            player_eligible: true,
            held_gun: Some(find_profile(gun_id).unwrap()),
            ..GunTracker::default()
        }
    }

    #[test]
    fn semi_auto_fires_on_press_only() {
        let mut tracker = tracker_for("deagle");
        let settings = settings("deagle");
        let now = Instant::now();
        assert!(evaluate_fire(&mut tracker, &settings, now, true).is_some());
        assert!(evaluate_fire(&mut tracker, &settings, now + Duration::from_millis(50), false).is_none());
        assert!(evaluate_fire(&mut tracker, &settings, now + Duration::from_millis(300), true).is_some());
    }

    #[test]
    fn automatic_repeats_while_button_is_held() {
        let mut tracker = tracker_for("ak47");
        let settings = settings("ak47");
        let now = Instant::now();
        let first = evaluate_fire(&mut tracker, &settings, now, true).unwrap();
        assert!(!first.plan.is_burst);
        assert!(evaluate_fire(&mut tracker, &settings, now + Duration::from_millis(50), false).is_none());
        let second = evaluate_fire(&mut tracker, &settings, now + Duration::from_millis(100), false).unwrap();
        assert!(second.plan.is_burst);
        assert!(evaluate_fire(&mut tracker, &settings, now + Duration::from_millis(150), false).is_none());
        assert!(evaluate_fire(&mut tracker, &settings, now + Duration::from_millis(200), false).is_some());
    }

    #[test]
    fn requires_alive_player_held_gun_and_selected_style() {
        let mut tracker = tracker_for("ak47");
        let now = Instant::now();
        let mut settings = settings("ak47");
        tracker.player_eligible = false;
        assert!(evaluate_fire(&mut tracker, &settings, now, true).is_none());
        tracker.player_eligible = true;
        tracker.held_gun = None;
        assert!(evaluate_fire(&mut tracker, &settings, now, true).is_none());
        tracker.held_gun = find_profile("ak47");
        settings.weapon_styles.clear();
        assert!(evaluate_fire(&mut tracker, &settings, now, true).is_none());
    }

    #[test]
    fn fire_trigger_does_not_depend_on_ammo_updates() {
        let mut tracker = tracker_for("ak47");
        let settings = settings("ak47");
        let now = Instant::now();
        let mut fired = 0;
        for step in 0..10 {
            let just_pressed = step == 0;
            let at = now + Duration::from_millis(step * 20);
            if evaluate_fire(&mut tracker, &settings, at, just_pressed).is_some() {
                fired += 1;
            }
        }
        assert_eq!(fired, 2);
    }

    #[test]
    fn every_profile_exposes_a_matching_gsi_name() {
        for profile in PROFILES {
            assert!(profile_for_gsi_name(profile.gsi_name).is_some());
            assert!(profile.fire_period > 0.0);
        }
    }
}

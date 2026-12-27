// SPDX-License-Identifier: AGPL-3.0-or-later
// GSI gunshot detection and replacement playback adapted from cs2-customizer
// (GPL-3.0-or-later): https://github.com/gufan0000/cs2-customizer

pub mod api;
mod ducker;
pub mod profiles;
pub mod settings;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufReader, Cursor};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex as StdMutex, RwLock as StdRwLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use gsi_cs2::Body;
use gsi_cs2::player::{Activity, Player};
use gsi_cs2::weapon::WeaponState;
use rodio::Source;
use tokio::sync::{Mutex, RwLock};
use tokio::time::sleep;
use tracing::{debug, warn};

use crate::soundpack::sound::{invalidate_audio_cache, read_audio_bytes};
use crate::util::logging::{local_state_dir, service_log};
use crate::util::state::AppState;

use ducker::GunAudioDucker;
use profiles::{
    DuckPlan, GunProfile, MAX_SHOTS_PER_PACKET, build_duck_plan, find_profile, is_burst,
    profile_for_gsi_name,
};
use settings::{
    GunSoundSettings, ensure_sounds_root, list_audio_files, load_settings, normalize_style_name,
    save_settings, scan_style_catalog,
};

const GUN_SOUNDS_DIR_NAME: &str = "GunSounds";
const DUCK_STATE_FILE_NAME: &str = "gun-sound-duck-state.json";
const GUN_SOUND_OUTPUT_GAIN: f32 = 1.0;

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

#[derive(Clone)]
struct ActiveWeapon {
    slot: String,
    gsi_name: String,
    ammo: u16,
}

struct GunTracker {
    active: Option<ActiveWeapon>,
    last_round: Option<u16>,
    last_fire: HashMap<&'static str, Instant>,
    fire_generation: HashMap<&'static str, u64>,
    global_generation: u64,
}

impl Default for GunTracker {
    fn default() -> Self {
        Self {
            active: None,
            last_round: None,
            last_fire: HashMap::new(),
            fire_generation: HashMap::new(),
            global_generation: 0,
        }
    }
}

impl GunTracker {
    fn reset(&mut self) {
        self.active = None;
        self.last_fire.clear();
        self.fire_generation.clear();
        self.global_generation = self.global_generation.wrapping_add(1);
    }
}

#[derive(Clone)]
struct ActiveInput {
    slot: String,
    gsi_name: String,
    gun: &'static GunProfile,
    ammo: u16,
}

struct ShotDecision {
    gun: &'static str,
    style: String,
    dropped: u16,
    profile: &'static GunProfile,
    plan: DuckPlan,
    global_generation: u64,
    shot_generation: u64,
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
            tracker.reset();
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
        let path = self.pick_variant(profile.id, &style).unwrap_or_else(|| files[0].clone());
        play_gun_file(app_state, &path)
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
        let active_input = player.and_then(active_weapon_input);

        if settings.enabled && eligible {
            if let Some(input) = active_input.as_ref() {
                if let Some(style) = settings.style_for(input.gun.id) {
                    self.ducker.prewarm();
                    self.prewarm_audio(input.gun, style);
                }
            }
        }

        let decision = {
            let mut tracker = self.tracker.lock().await;
            evaluate_observation(
                &mut tracker,
                &settings,
                round,
                eligible,
                active_input.clone(),
                Instant::now(),
            )
        };
        let Some(decision) = decision else {
            return;
        };

        let Some(path) = self.pick_variant(decision.gun, &decision.style) else {
            debug!("gunshot style has no playable files: {}/{}", decision.gun, decision.style);
            return;
        };

        let _ = self.ducker.duck(decision.plan);
        service_log(&format!(
            "gunshot replacement: {} style={} dropped={} burst={}",
            decision.gun, decision.style, decision.dropped, decision.plan.is_burst
        ));

        let runtime = Arc::clone(self);
        let playback_state = Arc::clone(app_state);
        let playback_path = path.clone();
        tokio::spawn(async move {
            if let Err(error) = play_gun_file(&playback_state, &playback_path).await {
                warn!(
                    "failed to play replacement gun sound {}: {error}",
                    playback_path.display()
                );
                runtime.ducker.restore_now();
            }
        });

        let extra_shots = decision.dropped.saturating_sub(1);
        for index in 1..=extra_shots {
            let delay = Duration::from_secs_f32(decision.profile.fire_period * index as f32);
            let extra_state = Arc::clone(app_state);
            let gun = decision.gun;
            let style = decision.style.clone();
            let global_generation = decision.global_generation;
            let shot_generation = decision.shot_generation;
            tokio::spawn(async move {
                sleep(delay).await;
                extra_state
                    .gun_sound
                    .play_extra_if_current(
                        &extra_state,
                        gun,
                        &style,
                        global_generation,
                        shot_generation,
                    )
                    .await;
            });
        }
    }

    async fn play_extra_if_current(
        &self,
        app_state: &Arc<AppState>,
        gun: &'static str,
        style: &str,
        global_generation: u64,
        shot_generation: u64,
    ) {
        let settings = self.settings.read().await.clone();
        if !settings.enabled || settings.style_for(gun) != Some(style) {
            return;
        }
        {
            let tracker = self.tracker.lock().await;
            if tracker.global_generation != global_generation
                || tracker.fire_generation.get(gun).copied() != Some(shot_generation)
            {
                return;
            }
        }
        if let Some(path) = self.pick_variant(gun, style) {
            if let Err(error) = play_gun_file(app_state, &path).await {
                warn!(
                    "failed to play delayed replacement gun sound {}: {error}",
                    path.display()
                );
            }
        }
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

fn active_weapon_input(player: &Player) -> Option<ActiveInput> {
    let (slot, weapon) = player
        .weapons
        .iter()
        .find(|(_, weapon)| matches!(weapon.state, WeaponState::Active))?;
    let weapon_name = serde_json::to_value(&weapon.name).ok()?;
    let gsi_name = weapon_name.as_str()?;
    let gun = profile_for_gsi_name(gsi_name)?;
    Some(ActiveInput {
        slot: slot.clone(),
        gsi_name: gsi_name.to_string(),
        gun,
        ammo: weapon.ammo_clip,
    })
}

fn is_eligible_local_player(player: &Player, provider_steamid: Option<&str>) -> bool {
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

fn evaluate_observation(
    tracker: &mut GunTracker,
    settings: &GunSoundSettings,
    round: Option<u16>,
    eligible: bool,
    active: Option<ActiveInput>,
    now: Instant,
) -> Option<ShotDecision> {
    if !eligible {
        tracker.reset();
        return None;
    }
    if let Some(round) = round {
        if tracker.last_round != Some(round) {
            tracker.reset();
            tracker.last_round = Some(round);
        }
    }
    let Some(active) = active else {
        tracker.reset();
        return None;
    };

    let same_weapon = tracker
        .active
        .as_ref()
        .is_some_and(|current| current.slot == active.slot && current.gsi_name == active.gsi_name);
    if !same_weapon {
        tracker.active = Some(ActiveWeapon {
            slot: active.slot,
            gsi_name: active.gsi_name,
            ammo: active.ammo,
        });
        tracker.fire_generation.clear();
        tracker.global_generation = tracker.global_generation.wrapping_add(1);
        return None;
    }

    let previous_ammo = tracker.active.as_ref().map(|current| current.ammo)?;
    if let Some(current) = tracker.active.as_mut() {
        current.ammo = active.ammo;
    }
    let dropped = previous_ammo.saturating_sub(active.ammo);
    if dropped == 0 || dropped > MAX_SHOTS_PER_PACKET {
        return None;
    }

    let style = settings.style_for(active.gun.id)?;
    let profile = active.gun;
    let elapsed = tracker
        .last_fire
        .get(profile.id)
        .map(|last| now.saturating_duration_since(*last));
    if let Some(elapsed) = elapsed {
        if elapsed.as_secs_f32() <= profile.min_fire_interval() {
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
    let shot_generation = {
        let entry = tracker.fire_generation.entry(profile.id).or_insert(0);
        *entry = entry.wrapping_add(1);
        *entry
    };
    Some(ShotDecision {
        gun: profile.id,
        style: style.to_string(),
        dropped,
        profile,
        plan,
        global_generation: tracker.global_generation,
        shot_generation,
    })
}

async fn play_gun_file(app_state: &Arc<AppState>, path: &Path) -> Result<()> {
    let path_text = path
        .to_str()
        .ok_or_else(|| anyhow!("audio path is not valid UTF-8"))?;
    let bytes = read_audio_bytes(path_text)
        .await
        .with_context(|| format!("failed to read {}", path.display()))?;
    let source = rodio::Decoder::new(BufReader::new(Cursor::new(bytes)))
        .with_context(|| format!("failed to decode {}", path.display()))?;
    let mixer = {
        let stream_handle = app_state.stream_handle.read().await;
        stream_handle.mixer().to_owned()
    };
    let volume = app_state.volume_percent.load(Ordering::Relaxed) as f32 / 100.0;
    mixer.add(source.amplify(volume.max(0.0) * GUN_SOUND_OUTPUT_GAIN));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gun_sound::profiles::PROFILES;

    fn settings(style_for_ak: bool) -> GunSoundSettings {
        let mut settings = GunSoundSettings {
            enabled: true,
            ..GunSoundSettings::default()
        };
        if style_for_ak {
            settings.weapon_styles.insert("ak47".to_string(), "test".to_string());
        }
        settings
    }

    fn active_ak(ammo: u16) -> ActiveInput {
        ActiveInput {
            slot: "weapon_0".to_string(),
            gsi_name: "weapon_ak47".to_string(),
            gun: find_profile("ak47").unwrap(),
            ammo,
        }
    }

    #[test]
    fn first_packet_sets_baseline_and_next_decrement_fires() {
        let mut tracker = GunTracker::default();
        let settings = settings(true);
        let now = Instant::now();
        assert!(evaluate_observation(&mut tracker, &settings, Some(1), true, Some(active_ak(30)), now).is_none());
        let first = evaluate_observation(
            &mut tracker,
            &settings,
            Some(1),
            true,
            Some(active_ak(29)),
            now + Duration::from_millis(100),
        );
        assert!(first.is_some());
    }

    #[test]
    fn ak_spray_at_real_packet_gaps_plays_every_packet() {
        let gaps = [62u64, 100, 126, 92, 75, 108, 150, 100, 85, 120];
        let mut tracker = GunTracker::default();
        let settings = settings(true);
        let start = Instant::now();
        let mut ammo = 40;
        let mut fired = 0;
        let mut now = start;
        for (index, gap) in gaps.iter().enumerate() {
            now += Duration::from_millis(*gap);
            let input = if index == 0 { active_ak(ammo) } else { ammo -= 1; active_ak(ammo) };
            if evaluate_observation(&mut tracker, &settings, Some(1), true, Some(input), now).is_some() {
                fired += 1;
            }
        }
        assert_eq!(fired, gaps.len() - 1);
    }

    #[test]
    fn disabled_style_updates_baseline_without_firing() {
        let mut tracker = GunTracker::default();
        let settings = settings(false);
        let now = Instant::now();
        assert!(evaluate_observation(&mut tracker, &settings, Some(1), true, Some(active_ak(30)), now).is_none());
        assert!(evaluate_observation(&mut tracker, &settings, Some(1), true, Some(active_ak(29)), now + Duration::from_millis(100)).is_none());
    }

    #[test]
    fn weapon_switch_death_and_round_change_reset_baseline() {
        let mut tracker = GunTracker::default();
        let settings = settings(true);
        let now = Instant::now();
        let _ = evaluate_observation(&mut tracker, &settings, Some(1), true, Some(active_ak(30)), now);
        assert!(evaluate_observation(&mut tracker, &settings, Some(1), true, None, now + Duration::from_millis(100)).is_none());
        assert!(evaluate_observation(&mut tracker, &settings, Some(1), true, Some(active_ak(29)), now + Duration::from_millis(200)).is_none());
        assert!(evaluate_observation(&mut tracker, &settings, Some(1), false, Some(active_ak(28)), now + Duration::from_millis(300)).is_none());
        assert!(evaluate_observation(&mut tracker, &settings, Some(1), true, Some(active_ak(27)), now + Duration::from_millis(400)).is_none());
        assert!(evaluate_observation(&mut tracker, &settings, Some(1), true, Some(active_ak(26)), now + Duration::from_millis(500)).is_some());
        assert!(evaluate_observation(&mut tracker, &settings, Some(2), true, Some(active_ak(25)), now + Duration::from_millis(600)).is_none());
    }

    #[test]
    fn multi_shot_packet_and_large_drop_are_bounded() {
        let mut tracker = GunTracker::default();
        let settings = settings(true);
        let now = Instant::now();
        let _ = evaluate_observation(&mut tracker, &settings, Some(1), true, Some(active_ak(30)), now);
        let decision = evaluate_observation(&mut tracker, &settings, Some(1), true, Some(active_ak(28)), now + Duration::from_millis(100)).unwrap();
        assert_eq!(decision.dropped, 2);
        let _ = evaluate_observation(&mut tracker, &settings, Some(1), true, Some(active_ak(28)), now + Duration::from_millis(200));
        assert!(evaluate_observation(&mut tracker, &settings, Some(1), true, Some(active_ak(1)), now + Duration::from_millis(300)).is_none());
    }

    #[test]
    fn every_profile_exposes_a_matching_gsi_name() {
        for profile in PROFILES {
            assert!(profile_for_gsi_name(profile.gsi_name).is_some());
            assert!(profile.fire_period > 0.0);
        }
    }
}

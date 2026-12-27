// SPDX-License-Identifier: AGPL-3.0-or-later

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use gsi_cs2::Body;
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, RwLock};
use tracing::{debug, warn};

use crate::gun_sound::settings::{is_supported_audio_extension, normalize_style_name};
use crate::gun_sound::{held_weapon_gsi_name, is_eligible_local_player};
use crate::soundpack::sound::{invalidate_audio_cache, play_audio_file};
use crate::util::logging::{local_state_dir, service_log};
use crate::util::state::AppState;

const SWITCH_SOUNDS_DIR_NAME: &str = "SwitchSounds";
const SETTINGS_FILE_NAME: &str = "switch-sound-settings.json";
const AUDIO_EXTENSIONS: [&str; 4] = ["wav", "mp3", "ogg", "m4a"];
const SWITCH_SOUND_OUTPUT_GAIN: f32 = 1.0;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct SwitchSoundSettings {
    pub enabled: bool,
    pub style: String,
}

impl SwitchSoundSettings {
    pub fn normalized(self) -> Result<Self, String> {
        let style = normalize_style_name(&self.style)?.unwrap_or_default();
        Ok(Self {
            enabled: self.enabled,
            style,
        })
    }

    pub fn active_style(&self) -> Option<&str> {
        (!self.style.is_empty()).then_some(self.style.as_str())
    }
}

pub struct SwitchSoundRuntime {
    state_root: PathBuf,
    sounds_root: PathBuf,
    settings: RwLock<SwitchSoundSettings>,
    tracker: Mutex<SwitchTracker>,
}

#[derive(Default)]
struct SwitchTracker {
    last_held: Option<String>,
    last_round: Option<u16>,
}

impl SwitchTracker {
    fn reset(&mut self) {
        self.last_held = None;
    }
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
        })
    }

    pub fn sounds_directory(&self) -> &Path {
        &self.sounds_root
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
        play_audio_file(app_state, &path, SWITCH_SOUND_OUTPUT_GAIN)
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
        let Some(path) = resolve_audio_file_in(&self.sounds_root, &event.style, &event.gsi_name)
        else {
            debug!("switch sound style has no matching file: {}", event.gsi_name);
            return;
        };
        service_log(&format!(
            "switch sound: {} style={}",
            event.gsi_name, event.style
        ));
        let playback_state = Arc::clone(app_state);
        tokio::spawn(async move {
            if let Err(error) = play_audio_file(&playback_state, &path, SWITCH_SOUND_OUTPUT_GAIN).await {
                warn!(
                    "failed to play switch sound {}: {error}",
                    path.display()
                );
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

#[derive(Serialize)]
pub struct SwitchSoundSettingsResponse {
    pub settings: SwitchSoundSettings,
    pub styles: BTreeMap<String, Vec<String>>,
    pub directory: String,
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
    }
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
        };
        assert!(evaluate_switch(&mut tracker, &disabled, Some(2), true, Some("weapon_ak47".into())).is_none());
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

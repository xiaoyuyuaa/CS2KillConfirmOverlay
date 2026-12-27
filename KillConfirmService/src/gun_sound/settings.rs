// SPDX-License-Identifier: AGPL-3.0-or-later

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tracing::warn;

use super::profiles::{
    DEFAULT_DUCK_RATIO, DEFAULT_RELEASE_MS, MAX_GUN_SOUND_VARIANTS, PROFILES, find_profile,
    is_disabled_style,
};

const SETTINGS_FILE_NAME: &str = "gun-sound-settings.json";
const GUN_SOUNDS_DIR_NAME: &str = "GunSounds";
const STYLE_EDGE_CHARS: &[char] = &['.', ' '];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct GunSoundSettings {
    pub enabled: bool,
    pub duck_ratio: f32,
    pub duck_release_ms: u32,
    pub weapon_styles: BTreeMap<String, String>,
}

impl Default for GunSoundSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            duck_ratio: DEFAULT_DUCK_RATIO,
            duck_release_ms: DEFAULT_RELEASE_MS,
            weapon_styles: BTreeMap::new(),
        }
    }
}

impl GunSoundSettings {
    pub fn normalized(mut self) -> Result<Self, String> {
        self.duck_ratio = if self.duck_ratio.is_finite() {
            self.duck_ratio.clamp(0.0, 1.0)
        } else {
            DEFAULT_DUCK_RATIO
        };
        self.duck_release_ms = self.duck_release_ms.min(2000);

        let mut cleaned = BTreeMap::new();
        for (gun, style) in self.weapon_styles {
            if find_profile(&gun).is_none() {
                return Err(format!("unknown gun profile: {gun}"));
            }
            match normalize_style_name(&style)? {
                Some(style) => {
                    cleaned.insert(gun, style);
                }
                None => {}
            }
        }
        self.weapon_styles = cleaned;
        Ok(self)
    }

    pub fn normalized_lenient(self) -> Self {
        let fallback = self.clone();
        match self.normalized() {
            Ok(settings) => settings,
            Err(error) => {
                warn!("ignoring invalid gun sound settings: {error}");
                let mut settings = GunSoundSettings {
                    enabled: fallback.enabled,
                    duck_ratio: if fallback.duck_ratio.is_finite() {
                        fallback.duck_ratio.clamp(0.0, 1.0)
                    } else {
                        DEFAULT_DUCK_RATIO
                    },
                    duck_release_ms: fallback.duck_release_ms.min(2000),
                    weapon_styles: BTreeMap::new(),
                };
                for (gun, style) in fallback.weapon_styles {
                    if find_profile(&gun).is_some() {
                        if let Ok(Some(style)) = normalize_style_name(&style) {
                            settings.weapon_styles.insert(gun, style);
                        }
                    }
                }
                settings
            }
        }
    }

    pub fn style_for(&self, gun: &str) -> Option<&str> {
        self.weapon_styles
            .get(gun)
            .map(String::as_str)
            .filter(|style| !is_disabled_style(style))
    }
}

pub fn normalize_style_name(style: &str) -> Result<Option<String>, String> {
    let trimmed = style.trim();
    if is_disabled_style(trimmed) {
        return Ok(None);
    }
    if trimmed.chars().count() > 80
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.chars().any(|ch| ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
        || trimmed.ends_with(STYLE_EDGE_CHARS)
    {
        return Err(format!("invalid gun sound style name: {style:?}"));
    }
    Ok(Some(trimmed.to_string()))
}

pub fn gun_sounds_root(state_root: &Path) -> PathBuf {
    state_root.join(GUN_SOUNDS_DIR_NAME)
}

pub fn guns_settings_path(state_root: &Path) -> PathBuf {
    state_root.join(SETTINGS_FILE_NAME)
}

pub fn load_settings(state_root: &Path) -> GunSoundSettings {
    let path = guns_settings_path(state_root);
    match fs::read_to_string(&path) {
        Ok(contents) => match serde_json::from_str::<GunSoundSettings>(&contents) {
            Ok(settings) => settings.normalized_lenient(),
            Err(error) => {
                warn!("failed to parse {}: {error}", path.display());
                GunSoundSettings::default()
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => GunSoundSettings::default(),
        Err(error) => {
            warn!("failed to read {}: {error}", path.display());
            GunSoundSettings::default()
        }
    }
}

pub fn save_settings(state_root: &Path, settings: &GunSoundSettings) -> Result<(), String> {
    fs::create_dir_all(state_root).map_err(|error| format!("create state dir failed: {error}"))?;
    let path = guns_settings_path(state_root);
    let json = serde_json::to_string_pretty(settings)
        .map_err(|error| format!("serialize gun sound settings failed: {error}"))?;
    fs::write(&path, json).map_err(|error| format!("write {} failed: {error}", path.display()))
}

pub fn ensure_sounds_root(state_root: &Path) -> Result<PathBuf, String> {
    let root = gun_sounds_root(state_root);
    fs::create_dir_all(&root).map_err(|error| format!("create {} failed: {error}", root.display()))?;
    Ok(root)
}

pub fn is_supported_audio_extension(extension: &str) -> bool {
    matches!(
        extension.to_ascii_lowercase().as_str(),
        "wav" | "mp3" | "ogg" | "m4a"
    )
}

pub fn list_audio_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !path.is_file() {
                return None;
            }
            let extension = path.extension()?.to_string_lossy();
            is_supported_audio_extension(&extension).then_some(path)
        })
        .collect::<Vec<_>>();
    files.sort_by_key(|path| path.file_name().map(|name| name.to_string_lossy().to_lowercase()));
    files.truncate(MAX_GUN_SOUND_VARIANTS);
    files
}

pub fn scan_style_catalog(state_root: &Path) -> BTreeMap<String, Vec<String>> {
    let root = gun_sounds_root(state_root);
    let mut catalog = BTreeMap::new();
    for profile in PROFILES {
        let gun_dir = root.join(profile.id);
        let mut styles = Vec::new();
        if let Ok(entries) = fs::read_dir(&gun_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() || list_audio_files(&path).is_empty() {
                    continue;
                }
                if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
                    styles.push(name.to_string());
                }
            }
        }
        styles.sort_by(|left, right| left.to_lowercase().cmp(&right.to_lowercase()));
        styles.dedup();
        catalog.insert(profile.id.to_string(), styles);
    }
    catalog
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_clamped_and_disabled_styles_are_removed() {
        let settings = GunSoundSettings {
            enabled: true,
            duck_ratio: 4.0,
            duck_release_ms: 99_999,
            weapon_styles: BTreeMap::from([
                ("ak47".to_string(), "ion-ak".to_string()),
                ("m4a1".to_string(), "0".to_string()),
            ]),
        }
        .normalized()
        .unwrap();
        assert_eq!(settings.duck_ratio, 1.0);
        assert_eq!(settings.duck_release_ms, 2000);
        assert_eq!(settings.style_for("ak47"), Some("ion-ak"));
        assert_eq!(settings.style_for("m4a1"), None);
        assert!(!settings.weapon_styles.contains_key("m4a1"));
    }

    #[test]
    fn style_names_reject_path_traversal() {
        assert_eq!(normalize_style_name("  ").unwrap(), None);
        assert_eq!(normalize_style_name("不启用").unwrap(), None);
        assert_eq!(normalize_style_name("离子AK").unwrap().as_deref(), Some("离子AK"));
        for bad in ["../x", "a/b", "a\\b", "x..y", "bad*name"] {
            assert!(normalize_style_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn invalid_guns_are_rejected_for_api_updates() {
        let settings = GunSoundSettings {
            weapon_styles: BTreeMap::from([("knife".to_string(), "x".to_string())]),
            ..GunSoundSettings::default()
        };
        assert!(settings.normalized().is_err());
    }
}

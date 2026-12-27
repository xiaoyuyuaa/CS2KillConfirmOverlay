// SPDX-License-Identifier: AGPL-3.0-or-later

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;
use serde::{Deserialize, Serialize};

use crate::util::state::AppState;

use super::profiles::{GunProfileView, PROFILES};
use super::settings::GunSoundSettings;

#[derive(Serialize)]
pub struct GunSoundSettingsResponse {
    pub settings: GunSoundSettings,
    pub styles: BTreeMap<String, Vec<String>>,
    pub profiles: Vec<GunProfileView>,
    pub directory: String,
    pub ducking_available: bool,
}

#[derive(Deserialize)]
pub struct GunSoundTestRequest {
    pub weapon: String,
    pub style: String,
}

#[derive(Serialize)]
pub struct GunSoundTestResponse {
    pub played: bool,
    pub file: String,
}

async fn snapshot(app_state: &Arc<AppState>) -> GunSoundSettingsResponse {
    let runtime = &app_state.gun_sound;
    GunSoundSettingsResponse {
        settings: runtime.settings_snapshot().await,
        styles: runtime.catalog().await,
        profiles: PROFILES.iter().map(|profile| profile.view()).collect(),
        directory: runtime.sounds_directory().to_string_lossy().to_string(),
        ducking_available: runtime.ducking_available(),
    }
}

pub async fn gun_sound_settings(
    State(app_state): State<Arc<AppState>>,
) -> Json<GunSoundSettingsResponse> {
    Json(snapshot(&app_state).await)
}

pub async fn set_gun_sound_settings(
    State(app_state): State<Arc<AppState>>,
    Json(request): Json<GunSoundSettings>,
) -> Result<Json<GunSoundSettingsResponse>, (StatusCode, String)> {
    app_state
        .gun_sound
        .apply_settings(request)
        .await
        .map_err(|error| (StatusCode::BAD_REQUEST, error))?;
    Ok(Json(snapshot(&app_state).await))
}

pub async fn test_gun_sound(
    State(app_state): State<Arc<AppState>>,
    Json(request): Json<GunSoundTestRequest>,
) -> Result<Json<GunSoundTestResponse>, (StatusCode, String)> {
    let path = app_state
        .gun_sound
        .test_play(&app_state, request.weapon.trim(), request.style.trim())
        .await
        .map_err(|error| (StatusCode::BAD_REQUEST, error))?;
    Ok(Json(GunSoundTestResponse {
        played: true,
        file: path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default(),
    }))
}

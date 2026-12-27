// SPDX-License-Identifier: AGPL-3.0-or-later
// Gunshot profiles and ducking shapes are adapted from cs2-customizer (GPL-3.0-or-later):
// https://github.com/gufan0000/cs2-customizer/blob/main/core/gun_sound_profiles.py

use serde::Serialize;

pub const FULL_AUTO_GATE_SCALE: f32 = 0.5;
pub const GATE_CEILING_SECONDS: f32 = 0.060;
pub const MAX_SHOTS_PER_PACKET: u16 = 3;
pub const MAX_GUN_SOUND_VARIANTS: usize = 5;
pub const DEFAULT_DUCK_RATIO: f32 = 0.18;
pub const DEFAULT_RELEASE_MS: u32 = 120;

const DISABLED_STYLES: &[&str] = &["", "0", "none", "off", "disabled", "不启用", "未启用"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Pistol,
    Smg,
    Rifle,
    Shotgun,
    MachineGun,
    Special,
}

#[derive(Clone, Copy, Debug)]
pub struct Tuning {
    pub duck_ratio_scale: f32,
    pub peak_ratio_scale: f32,
    pub peak_ms: u32,
    pub release_scale: f32,
    pub burst_window: f32,
    pub burst_duck_ratio_scale: f32,
    pub burst_peak_ratio_scale: f32,
    pub burst_peak_ms: u32,
    pub burst_release_scale: f32,
    pub burst_hold_scale: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct GunProfile {
    pub id: &'static str,
    pub display_name: &'static str,
    pub group: &'static str,
    pub gsi_name: &'static str,
    pub family: Family,
    pub fire_period: f32,
    pub automatic: bool,
    pub mute_duration: f32,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct DuckPlan {
    pub sustain_ratio: f32,
    pub peak_ratio: f32,
    pub peak_ms: u32,
    pub hold_seconds: f32,
    pub release_ms: u32,
    pub is_burst: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct GunProfileView {
    pub id: &'static str,
    pub display_name: &'static str,
    pub group: &'static str,
    pub automatic: bool,
}

fn family_tuning(family: Family) -> Tuning {
    match family {
        Family::Pistol => Tuning {
            duck_ratio_scale: 0.70,
            peak_ratio_scale: 0.38,
            peak_ms: 46,
            release_scale: 1.24,
            burst_window: 0.24,
            burst_duck_ratio_scale: 0.52,
            burst_peak_ratio_scale: 0.28,
            burst_peak_ms: 26,
            burst_release_scale: 1.90,
            burst_hold_scale: 1.30,
        },
        Family::Smg => Tuning {
            duck_ratio_scale: 0.62,
            peak_ratio_scale: 0.30,
            peak_ms: 34,
            release_scale: 1.36,
            burst_window: 0.18,
            burst_duck_ratio_scale: 0.42,
            burst_peak_ratio_scale: 0.20,
            burst_peak_ms: 20,
            burst_release_scale: 2.10,
            burst_hold_scale: 1.42,
        },
        Family::Rifle => Tuning {
            duck_ratio_scale: 0.70,
            peak_ratio_scale: 0.36,
            peak_ms: 40,
            release_scale: 1.28,
            burst_window: 0.20,
            burst_duck_ratio_scale: 0.48,
            burst_peak_ratio_scale: 0.22,
            burst_peak_ms: 24,
            burst_release_scale: 2.00,
            burst_hold_scale: 1.38,
        },
        Family::Shotgun => Tuning {
            duck_ratio_scale: 0.92,
            peak_ratio_scale: 0.52,
            peak_ms: 68,
            release_scale: 1.10,
            burst_window: 0.32,
            burst_duck_ratio_scale: 0.78,
            burst_peak_ratio_scale: 0.42,
            burst_peak_ms: 40,
            burst_release_scale: 1.26,
            burst_hold_scale: 1.12,
        },
        Family::MachineGun => Tuning {
            duck_ratio_scale: 0.58,
            peak_ratio_scale: 0.26,
            peak_ms: 30,
            release_scale: 1.48,
            burst_window: 0.16,
            burst_duck_ratio_scale: 0.38,
            burst_peak_ratio_scale: 0.18,
            burst_peak_ms: 18,
            burst_release_scale: 2.20,
            burst_hold_scale: 1.50,
        },
        Family::Special => Tuning {
            duck_ratio_scale: 0.96,
            peak_ratio_scale: 0.50,
            peak_ms: 70,
            release_scale: 1.12,
            burst_window: 0.40,
            burst_duck_ratio_scale: 0.84,
            burst_peak_ratio_scale: 0.42,
            burst_peak_ms: 42,
            burst_release_scale: 1.26,
            burst_hold_scale: 1.10,
        },
    }
}

impl GunProfile {
    pub fn tuning(&self) -> Tuning {
        let mut tuning = family_tuning(self.family);
        if self.automatic {
            tuning.burst_window = 0.30;
            tuning.burst_duck_ratio_scale = 1.10;
            tuning.burst_peak_ratio_scale = 1.10;
        }
        match self.id {
            "usp" => {
                tuning.duck_ratio_scale = 0.68;
                tuning.peak_ratio_scale = 0.36;
                tuning.peak_ms = 48;
                tuning.release_scale = 1.22;
                tuning.burst_window = 0.24;
                tuning.burst_duck_ratio_scale = 0.50;
                tuning.burst_peak_ratio_scale = 0.26;
                tuning.burst_peak_ms = 28;
                tuning.burst_release_scale = 1.95;
                tuning.burst_hold_scale = 1.34;
            }
            "deagle" => {
                tuning.duck_ratio_scale = 0.74;
                tuning.peak_ratio_scale = 0.44;
                tuning.peak_ms = 60;
                tuning.release_scale = 1.24;
                tuning.burst_window = 0.30;
                tuning.burst_duck_ratio_scale = 0.54;
                tuning.burst_peak_ratio_scale = 0.30;
                tuning.burst_peak_ms = 40;
                tuning.burst_release_scale = 1.82;
                tuning.burst_hold_scale = 1.24;
            }
            "revolver" => {
                tuning.duck_ratio_scale = 0.90;
                tuning.peak_ratio_scale = 0.52;
                tuning.peak_ms = 70;
                tuning.release_scale = 1.20;
                tuning.burst_window = 0.34;
                tuning.burst_duck_ratio_scale = 0.76;
                tuning.burst_peak_ratio_scale = 0.44;
                tuning.burst_peak_ms = 48;
                tuning.burst_release_scale = 1.38;
                tuning.burst_hold_scale = 1.12;
            }
            "awp" => {
                tuning.duck_ratio_scale = 1.00;
                tuning.peak_ratio_scale = 0.54;
                tuning.peak_ms = 78;
                tuning.release_scale = 1.05;
                tuning.burst_window = 0.34;
                tuning.burst_duck_ratio_scale = 0.92;
                tuning.burst_peak_ratio_scale = 0.46;
                tuning.burst_peak_ms = 54;
                tuning.burst_release_scale = 1.18;
                tuning.burst_hold_scale = 1.10;
            }
            "ssg08" => {
                tuning.duck_ratio_scale = 0.96;
                tuning.peak_ratio_scale = 0.54;
                tuning.peak_ms = 82;
                tuning.release_scale = 1.08;
                tuning.burst_window = 0.36;
                tuning.burst_duck_ratio_scale = 0.88;
                tuning.burst_peak_ratio_scale = 0.46;
                tuning.burst_peak_ms = 58;
                tuning.burst_release_scale = 1.20;
                tuning.burst_hold_scale = 1.10;
            }
            "scar20" | "g3sg1" => {
                tuning.duck_ratio_scale = 0.68;
                tuning.peak_ratio_scale = 0.34;
                tuning.peak_ms = 44;
                tuning.release_scale = 1.30;
                tuning.burst_window = 0.26;
                tuning.burst_duck_ratio_scale = 0.48;
                tuning.burst_peak_ratio_scale = 0.24;
                tuning.burst_peak_ms = 24;
                tuning.burst_release_scale = 2.00;
                tuning.burst_hold_scale = 1.36;
            }
            "nova" => {
                tuning.duck_ratio_scale = 0.94;
                tuning.peak_ratio_scale = 0.52;
                tuning.peak_ms = 72;
                tuning.release_scale = 1.08;
                tuning.burst_window = 0.34;
                tuning.burst_duck_ratio_scale = 0.82;
                tuning.burst_peak_ratio_scale = 0.42;
                tuning.burst_peak_ms = 46;
                tuning.burst_release_scale = 1.22;
                tuning.burst_hold_scale = 1.10;
            }
            "mag7" | "sawedoff" => {
                tuning.duck_ratio_scale = 0.90;
                tuning.peak_ratio_scale = 0.50;
                tuning.peak_ms = 60;
                tuning.release_scale = 1.10;
                tuning.burst_window = 0.30;
                tuning.burst_duck_ratio_scale = 0.76;
                tuning.burst_peak_ratio_scale = 0.40;
                tuning.burst_peak_ms = 36;
                tuning.burst_release_scale = 1.30;
                tuning.burst_hold_scale = 1.15;
            }
            _ => {}
        }
        tuning
    }

    pub fn min_fire_interval(&self) -> f32 {
        (self.fire_period * FULL_AUTO_GATE_SCALE).min(GATE_CEILING_SECONDS)
    }

    pub fn view(&self) -> GunProfileView {
        GunProfileView {
            id: self.id,
            display_name: self.display_name,
            group: self.group,
            automatic: self.automatic,
        }
    }
}

macro_rules! profile {
    ($id:literal, $display:literal, $group:literal, $gsi:literal, $family:ident, $period:literal, $auto:literal, $mute:literal) => {
        GunProfile {
            id: $id,
            display_name: $display,
            group: $group,
            gsi_name: $gsi,
            family: Family::$family,
            fire_period: $period,
            automatic: $auto,
            mute_duration: $mute,
        }
    };
}

pub const PROFILES: &[GunProfile] = &[
    profile!("glock", "Glock-18", "pistol", "weapon_glock", Pistol, 0.150, false, 0.20),
    profile!("usp", "USP-S", "pistol", "weapon_usp_silencer", Pistol, 0.170, false, 0.20),
    profile!("hkp2000", "P2000", "pistol", "weapon_hkp2000", Pistol, 0.170, false, 0.20),
    profile!("p250", "P250", "pistol", "weapon_p250", Pistol, 0.150, false, 0.20),
    profile!("fiveseven", "Five-SeveN", "pistol", "weapon_fiveseven", Pistol, 0.150, false, 0.20),
    profile!("cz75a", "CZ75-Auto", "pistol", "weapon_cz75a", Pistol, 0.100, true, 0.18),
    profile!("elite", "Dual Berettas", "pistol", "weapon_elite", Pistol, 0.120, false, 0.18),
    profile!("deagle", "Desert Eagle", "pistol", "weapon_deagle", Pistol, 0.224, false, 0.40),
    profile!("revolver", "R8 Revolver", "pistol", "weapon_revolver", Pistol, 0.300, false, 0.40),
    profile!("tec9", "Tec-9", "pistol", "weapon_tec9", Pistol, 0.120, false, 0.20),
    profile!("mac10", "MAC-10", "smg", "weapon_mac10", Smg, 0.075, true, 0.20),
    profile!("mp9", "MP9", "smg", "weapon_mp9", Smg, 0.070, true, 0.20),
    profile!("mp7", "MP7", "smg", "weapon_mp7", Smg, 0.080, true, 0.20),
    profile!("ump45", "UMP-45", "smg", "weapon_ump45", Smg, 0.090, true, 0.20),
    profile!("p90", "P90", "smg", "weapon_p90", Smg, 0.070, true, 0.22),
    profile!("bizon", "PP-Bizon", "smg", "weapon_bizon", Smg, 0.080, true, 0.22),
    profile!("mp5sd", "MP5-SD", "smg", "weapon_mp5sd", Smg, 0.080, true, 0.20),
    profile!("ak47", "AK-47", "rifle", "weapon_ak47", Rifle, 0.100, true, 0.24),
    profile!("m4a1", "M4A4", "rifle", "weapon_m4a1", Rifle, 0.090, true, 0.24),
    profile!("m4a1_silencer", "M4A1-S", "rifle", "weapon_m4a1_silencer", Rifle, 0.100, true, 0.24),
    profile!("famas", "FAMAS", "rifle", "weapon_famas", Rifle, 0.090, true, 0.24),
    profile!("galilar", "Galil AR", "rifle", "weapon_galilar", Rifle, 0.090, true, 0.24),
    profile!("aug", "AUG", "rifle", "weapon_aug", Rifle, 0.100, true, 0.24),
    profile!("sg556", "SG 553", "rifle", "weapon_sg556", Rifle, 0.110, true, 0.24),
    profile!("awp", "AWP", "sniper", "weapon_awp", Special, 1.463, false, 0.50),
    profile!("ssg08", "SSG 08", "sniper", "weapon_ssg08", Special, 1.250, false, 0.40),
    profile!("scar20", "SCAR-20", "sniper", "weapon_scar20", Rifle, 0.250, false, 0.40),
    profile!("g3sg1", "G3SG1", "sniper", "weapon_g3sg1", Rifle, 0.250, false, 0.40),
    profile!("nova", "Nova", "shotgun", "weapon_nova", Shotgun, 0.882, false, 0.30),
    profile!("xm1014", "XM1014", "shotgun", "weapon_xm1014", Shotgun, 0.350, false, 0.24),
    profile!("mag7", "MAG-7", "shotgun", "weapon_mag7", Shotgun, 0.850, false, 0.30),
    profile!("sawedoff", "Sawed-Off", "shotgun", "weapon_sawedoff", Shotgun, 0.850, false, 0.30),
    profile!("m249", "M249", "machine_gun", "weapon_m249", MachineGun, 0.080, true, 0.22),
    profile!("negev", "Negev", "machine_gun", "weapon_negev", MachineGun, 0.075, true, 0.22),
    profile!("taser", "Zeus x27", "special", "weapon_taser", Special, 0.800, false, 0.35),
];

pub fn find_profile(id: &str) -> Option<&'static GunProfile> {
    PROFILES.iter().find(|profile| profile.id == id)
}

pub fn profile_for_gsi_name(gsi_name: &str) -> Option<&'static GunProfile> {
    PROFILES.iter().find(|profile| profile.gsi_name == gsi_name)
}

pub fn is_disabled_style(style: &str) -> bool {
    DISABLED_STYLES.contains(&style.trim().to_ascii_lowercase().as_str())
        || DISABLED_STYLES.contains(&style.trim())
}

fn clamp_ratio(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        DEFAULT_DUCK_RATIO
    }
}

fn clamp_time_ms(value: f32) -> u32 {
    if value.is_finite() {
        value.clamp(0.0, 2000.0).round() as u32
    } else {
        DEFAULT_RELEASE_MS
    }
}

pub fn build_duck_plan(
    profile: &GunProfile,
    base_ratio: f32,
    base_release_ms: u32,
    is_burst: bool,
) -> DuckPlan {
    let tuning = profile.tuning();
    let base_ratio = clamp_ratio(base_ratio);
    let sustain_scale = if is_burst {
        tuning.burst_duck_ratio_scale
    } else {
        tuning.duck_ratio_scale
    };
    let peak_scale = if is_burst {
        tuning.burst_peak_ratio_scale
    } else {
        tuning.peak_ratio_scale
    };
    let release_scale = if is_burst {
        tuning.burst_release_scale
    } else {
        tuning.release_scale
    };
    let sustain_ratio = clamp_ratio(base_ratio * sustain_scale);
    let peak_ratio = sustain_ratio.min(clamp_ratio(base_ratio * peak_scale));
    let release_ms = clamp_time_ms(base_release_ms as f32 * release_scale);
    let mut hold_seconds = profile.mute_duration.max(0.0);
    if is_burst {
        hold_seconds = hold_seconds.max(hold_seconds * tuning.burst_hold_scale);
    }

    DuckPlan {
        sustain_ratio,
        peak_ratio,
        peak_ms: if is_burst {
            tuning.burst_peak_ms
        } else {
            tuning.peak_ms
        },
        hold_seconds,
        release_ms,
        is_burst,
    }
}

pub fn is_burst(profile: &GunProfile, shot_interval: Option<f32>) -> bool {
    shot_interval
        .filter(|interval| *interval > 0.0)
        .map(|interval| interval <= profile.tuning().burst_window)
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_table_covers_all_supported_weapons() {
        assert_eq!(PROFILES.len(), 35);
        assert_eq!(PROFILES.iter().filter(|profile| profile.automatic).count(), 17);
        assert_eq!(find_profile("ak47").unwrap().display_name, "AK-47");
        assert_eq!(profile_for_gsi_name("weapon_usp_silencer").unwrap().id, "usp");
        assert_eq!(profile_for_gsi_name("weapon_ak47").unwrap().id, "ak47");
    }

    #[test]
    fn gate_never_exceeds_the_packet_floor() {
        for profile in PROFILES {
            let gate = profile.min_fire_interval();
            assert!(gate > 0.0);
            assert!(gate <= GATE_CEILING_SECONDS);
            assert!(gate < 0.062);
        }
    }

    #[test]
    fn full_auto_burst_keeps_a_flat_rhythm_skeleton() {
        for profile in PROFILES.iter().filter(|profile| profile.automatic) {
            let plan = build_duck_plan(profile, DEFAULT_DUCK_RATIO, DEFAULT_RELEASE_MS, true);
            assert!(
                (0.18..=0.22).contains(&plan.sustain_ratio),
                "{} left {:.3}",
                profile.id,
                plan.sustain_ratio
            );
            assert!((plan.peak_ratio - plan.sustain_ratio).abs() < f32::EPSILON);
        }
    }

    #[test]
    fn burst_classification_uses_weapon_profile() {
        let ak = find_profile("ak47").unwrap();
        let awp = find_profile("awp").unwrap();
        assert!(is_burst(ak, Some(0.126)));
        assert!(!is_burst(awp, Some(0.8)));
        assert!(!is_burst(ak, None));
    }
}

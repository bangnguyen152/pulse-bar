use crate::sensors::power::{EvnTariffMode, PsuRating};
use crate::storage::{quarantine, read_patiently, write_atomic, ReadOutcome};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnowDensity {
    Off,
    Light,
    Normal,
    Heavy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionMode {
    MonitorFps,
    Eco,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    Auto,
    Dark,
    Light,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub snow_density: SnowDensity,
    pub motion_mode: MotionMode,
    pub nudge_px: i32,
    pub refresh_ms: u64,
    pub warn_temp_c: u8,
    pub hot_temp_c: u8,
    pub theme: ThemeMode,
    pub autostart: bool,
    pub psu_watts: u32,
    pub psu_rating: PsuRating,
    pub base_system_w: u16,
    pub evn_tariff: EvnTariffMode,
    pub custom_vnd_per_kwh: u32,
    /// Look for a new version now and then (a request to github.com).
    pub check_updates: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            snow_density: SnowDensity::Normal,
            motion_mode: MotionMode::MonitorFps,
            nudge_px: 0,
            refresh_ms: 1000,
            warn_temp_c: 70,
            hot_temp_c: 85,
            theme: ThemeMode::Auto,
            autostart: false,
            psu_watts: 750,
            psu_rating: PsuRating::Bronze230v,
            base_system_w: 28,
            evn_tariff: EvnTariffMode::Tier3,
            custom_vnd_per_kwh: 3126,
            check_updates: true,
        }
    }
}

pub fn resolve_config_path(exe_dir: &Path, appdata_dir: &Path) -> PathBuf {
    if exe_dir.is_dir() {
        let probe = exe_dir.join(".pulsebar_write_probe");
        if std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&probe)
            .is_ok()
        {
            let _ = std::fs::remove_file(&probe);
            return exe_dir.join("config.json");
        }
    }
    appdata_dir.join("PulseBar").join("config.json")
}

pub fn default_config_path() -> PathBuf {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    let appdata = directories::BaseDirs::new()
        .map(|d| d.config_dir().to_path_buf())
        .unwrap_or_else(|| exe_dir.clone());
    let path = resolve_config_path(&exe_dir, &appdata);
    if path.parent() != Some(exe_dir.as_path()) {
        adopt_data_from(&exe_dir, &path);
    }
    path
}

/// Older versions ran elevated and could write next to the program even in protected folders.
/// Take that data along when the normal rights of this version put it in %AppData% instead.
fn adopt_data_from(exe_dir: &Path, config_path: &Path) {
    let Some(target_dir) = config_path.parent() else { return };
    for name in ["config.json", "energy.json"] {
        let (from, to) = (exe_dir.join(name), target_dir.join(name));
        if from.is_file() && !to.exists() {
            let _ = std::fs::create_dir_all(target_dir);
            let _ = std::fs::copy(from, to);
        }
    }
}

pub fn sanitize(mut cfg: AppConfig) -> AppConfig {
    cfg.nudge_px = cfg.nudge_px.clamp(-40, 40);
    cfg.refresh_ms = match cfg.refresh_ms {
        0..=749 => 500,
        750..=1499 => 1000,
        _ => 2000,
    };
    cfg.warn_temp_c = cfg.warn_temp_c.clamp(45, 90);
    let min_hot = cfg.warn_temp_c.saturating_add(5).min(100);
    cfg.hot_temp_c = cfg.hot_temp_c.clamp(min_hot, 100);
    if cfg.warn_temp_c >= cfg.hot_temp_c {
        cfg.warn_temp_c = cfg.hot_temp_c.saturating_sub(5);
    }
    cfg.psu_watts = cfg.psu_watts.clamp(300, 2000);
    cfg.base_system_w = cfg.base_system_w.clamp(10, 120);
    cfg.custom_vnd_per_kwh = cfg.custom_vnd_per_kwh.clamp(500, 20_000);
    cfg
}

/// Keeps every setting that is still readable and falls back to the default for the others.
fn salvage(bytes: &[u8]) -> Option<AppConfig> {
    let found = serde_json::from_slice::<serde_json::Value>(bytes).ok()?;
    let mut merged = serde_json::to_value(AppConfig::default()).ok()?;
    let keys: Vec<String> = merged.as_object()?.keys().cloned().collect();
    for key in keys {
        let Some(value) = found.get(&key) else { continue };
        let mut attempt = merged.clone();
        attempt[&key] = value.clone();
        if serde_json::from_value::<AppConfig>(attempt.clone()).is_ok() {
            merged = attempt;
        }
    }
    serde_json::from_value(merged).ok()
}

/// The flag is true when the file was damaged. The original is then kept as `config.hong-*.json`.
pub fn load_config(path: &Path) -> (AppConfig, bool) {
    let bytes = match read_patiently(path) {
        ReadOutcome::Bytes(b) => b,
        _ => return (AppConfig::default(), false),
    };
    if let Ok(cfg) = serde_json::from_slice::<AppConfig>(&bytes) {
        return (sanitize(cfg), false);
    }
    let cfg = salvage(&bytes).map(sanitize).unwrap_or_default();
    quarantine(path);
    (cfg, true)
}

pub fn save_config(path: &Path, cfg: &AppConfig) -> Result<(), String> {
    let json = serde_json::to_string_pretty(&sanitize(cfg.clone()))
        .map_err(|e| format!("Không lưu được cài đặt: {e}"))?;
    write_atomic(path, json.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn test_resolve_config_path_prefers_writable_exe_dir() {
        let base = std::env::temp_dir().join("pulsebar_cfg_writable");
        let _ = fs::remove_dir_all(&base);
        let exe_dir = base.join("portable");
        let appdata = base.join("appdata");
        fs::create_dir_all(&exe_dir).unwrap();
        let resolved = resolve_config_path(&exe_dir, &appdata);
        assert_eq!(resolved, exe_dir.join("config.json"));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_resolve_config_path_falls_back_when_dir_readonly() {
        let base = std::env::temp_dir().join("pulsebar_cfg_missing");
        let missing_exe = base.join("nonexistent_protected_dir");
        let appdata = base.join("appdata");
        let resolved = resolve_config_path(&missing_exe, &appdata);
        assert_eq!(resolved, appdata.join("PulseBar").join("config.json"));
    }

    #[test]
    fn test_sanitize_clamps_invalid_config_values() {
        let bad = AppConfig {
            nudge_px: 500,
            refresh_ms: 0,
            warn_temp_c: 90,
            hot_temp_c: 80,
            ..AppConfig::default()
        };
        let clean = sanitize(bad);
        assert_eq!(clean.nudge_px, 40);
        assert_eq!(clean.refresh_ms, 500);
        assert!(clean.warn_temp_c < clean.hot_temp_c);
    }

    #[test]
    fn test_load_corrupt_json_returns_defaults_and_keeps_the_file() {
        let dir = crate::storage::test_dir("cfg_corrupt");
        let path = dir.join("config.json");
        fs::write(&path, "{broken json").unwrap();
        assert_eq!(load_config(&path), (AppConfig::default(), true));
        let kept = fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();
        assert_eq!(fs::read_to_string(kept).unwrap(), "{broken json");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn test_one_bad_setting_does_not_reset_the_others() {
        let dir = crate::storage::test_dir("cfg_salvage");
        let path = dir.join("config.json");
        fs::write(&path, r#"{"theme":"purple","nudge_px":-7,"snow_density":"heavy"}"#).unwrap();
        let (cfg, damaged) = load_config(&path);
        assert!(damaged);
        assert_eq!((cfg.theme, cfg.nudge_px), (ThemeMode::Auto, -7));
        assert_eq!(cfg.snow_density, SnowDensity::Heavy);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn test_settings_of_version_1_2_5_are_accepted() {
        let dir = crate::storage::test_dir("cfg_old");
        let path = dir.join("config.json");
        fs::write(&path, r#"{"snow_density":"heavy","evn_tariff":"tier2","update_dir":"C:\\x"}"#).unwrap();
        let (cfg, damaged) = load_config(&path);
        assert!(!damaged && cfg.check_updates);
        assert_eq!(cfg.evn_tariff, EvnTariffMode::Tier2);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn test_data_next_to_a_protected_exe_is_taken_along_once() {
        let dir = crate::storage::test_dir("cfg_adopt");
        let (exe, target) = (dir.join("exe"), dir.join("data").join("config.json"));
        fs::create_dir_all(&exe).unwrap();
        fs::write(exe.join("energy.json"), "old").unwrap();
        adopt_data_from(&exe, &target);
        let copy = target.with_file_name("energy.json");
        assert_eq!(fs::read_to_string(&copy).unwrap(), "old");
        fs::write(&copy, "new").unwrap();
        adopt_data_from(&exe, &target);
        assert_eq!(fs::read_to_string(&copy).unwrap(), "new");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn test_save_and_reload_roundtrip() {
        let base = std::env::temp_dir().join("pulsebar_cfg_roundtrip");
        let _ = fs::remove_dir_all(&base);
        let path = base.join("config.json");
        let cfg = AppConfig {
            snow_density: SnowDensity::Heavy,
            nudge_px: -12,
            refresh_ms: 500,
            warn_temp_c: 65,
            hot_temp_c: 82,
            ..AppConfig::default()
        };
        save_config(&path, &cfg).unwrap();
        let (reloaded, _) = load_config(&path);
        assert_eq!(reloaded, cfg);
        let _ = fs::remove_dir_all(&base);
    }
}

use crate::sensors::power::{EvnTariffMode, PsuRating};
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
    pub update_dir: String,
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
            update_dir: crate::updater::default_update_dir(),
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
    resolve_config_path(&exe_dir, &appdata)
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
    if cfg.update_dir.trim().is_empty() {
        cfg.update_dir = crate::updater::default_update_dir();
    }
    cfg
}

pub fn load_config(path: &Path) -> AppConfig {
    match std::fs::read_to_string(path) {
        Ok(raw) => match serde_json::from_str::<AppConfig>(&raw) {
            Ok(cfg) => sanitize(cfg),
            Err(_) => AppConfig::default(),
        },
        Err(_) => AppConfig::default(),
    }
}

pub fn save_config(path: &Path, cfg: &AppConfig) -> Result<(), String> {
    let clean = sanitize(cfg.clone());
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Không tạo được thư mục cấu hình: {e}"))?;
    }
    let json = serde_json::to_string_pretty(&clean)
        .map_err(|e| format!("Không tuần tự hóa được cấu hình: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json).map_err(|e| format!("Không ghi được file tạm: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Không lưu được cấu hình: {e}")
    })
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
    fn test_load_corrupt_json_returns_defaults() {
        let path = std::env::temp_dir().join("pulsebar_corrupt.json");
        fs::write(&path, "{broken json").unwrap();
        let cfg = load_config(&path);
        assert_eq!(cfg, AppConfig::default());
        let _ = fs::remove_file(&path);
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
        let reloaded = load_config(&path);
        assert_eq!(reloaded, cfg);
        let _ = fs::remove_dir_all(&base);
    }
}

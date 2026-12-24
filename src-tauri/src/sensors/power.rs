use crate::storage::{keep_copy, quarantine, read_patiently, write_atomic, ReadOutcome};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use windows::Win32::System::SystemInformation::GetLocalTime;

const EVN_VAT_MULT: f64 = 1.08; // 8% VAT

// EVN Residential 5-Tier Tariff (QĐ 2892/QĐ-BCT, effective 01/11/2026, pre-VAT VND/kWh)
const EVN_TIERS_PRE_VAT: [(f64, f64); 5] = [
    (100.0, 1901.0), // Tier 1: 0 - 100 kWh
    (100.0, 2289.0), // Tier 2: 101 - 200 kWh
    (200.0, 2894.0), // Tier 3: 201 - 400 kWh
    (300.0, 3456.0), // Tier 4: 401 - 700 kWh
    (f64::INFINITY, 3844.0), // Tier 5: > 700 kWh
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PsuRating {
    Standard,
    Bronze230v,
    Gold,
    Platinum,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvnTariffMode {
    Progressive5Tier,
    Tier1,
    Tier2,
    Tier3,
    Tier4,
    Tier5,
    Custom,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnergyStore {
    pub day_key: String,   // YYYY-MM-DD
    pub month_key: String, // YYYY-MM
    #[serde(default)]
    pub year_key: String,  // YYYY
    pub today_wh: f64,
    pub month_wh: f64,
    #[serde(default)]
    pub year_wh: f64,
    #[serde(default)]
    pub daily_wh: BTreeMap<String, f64>,   // "YYYY-MM-DD" -> Wh
    #[serde(default)]
    pub monthly_wh: BTreeMap<String, f64>, // "YYYY-MM" -> Wh
    #[serde(default)]
    pub yearly_wh: BTreeMap<String, f64>,  // "YYYY" -> Wh
}

#[derive(Debug, Clone, Serialize)]
pub struct PeriodEnergyItem {
    pub key: String,
    pub label: String,
    pub kwh: f64,
    pub vnd: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PowerMetrics {
    pub cpu_w: f32,
    pub cpu_measured: bool,
    pub gpu_w: f32,
    pub dram_w: Option<f32>,
    pub base_w: f32,
    pub dc_total_w: f32,
    pub wall_w: f32,
    pub psu_efficiency_pct: f32,
    pub today_kwh: f64,
    pub month_kwh: f64,
    pub year_kwh: f64,
    pub today_vnd: u64,
    pub month_vnd: u64,
    pub year_vnd: u64,
    pub effective_vnd_per_kwh: u32,
    pub tariff_label: String,
}

/// Fetched when the history page opens, not sent along with every reading.
#[derive(Debug, Clone, Default, Serialize)]
pub struct EnergyHistory {
    pub daily: Vec<PeriodEnergyItem>,
    pub monthly: Vec<PeriodEnergyItem>,
    pub yearly: Vec<PeriodEnergyItem>,
}

pub fn local_date_keys() -> (String, String, String) {
    let st = unsafe { GetLocalTime() };
    let day = format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay);
    let month = format!("{:04}-{:02}", st.wYear, st.wMonth);
    let year = format!("{:04}", st.wYear);
    (day, month, year)
}

pub fn rapl_energy_unit_joules(msr_606: u64) -> Option<f64> {
    let esu = ((msr_606 >> 8) & 0x1F) as u32;
    if esu == 0 || esu > 30 {
        return None;
    }
    Some(1.0 / ((1u64 << esu) as f64))
}

pub fn rapl_power_watts(prev_raw: u32, curr_raw: u32, unit_j: f64, dt_sec: f64) -> Option<f32> {
    if !unit_j.is_finite() || unit_j <= 0.0 || !dt_sec.is_finite() || dt_sec < 0.05 {
        return None;
    }
    let delta = curr_raw.wrapping_sub(prev_raw);
    let watts = (delta as f64 * unit_j) / dt_sec;
    if watts.is_finite() && (0.0..=500.0).contains(&watts) {
        Some(watts as f32)
    } else {
        None
    }
}

fn lerp_curve(x: f32, pts: &[(f32, f32)]) -> f32 {
    if x <= pts[0].0 {
        return pts[0].1;
    }
    for win in pts.windows(2) {
        let (x0, y0) = win[0];
        let (x1, y1) = win[1];
        if x <= x1 {
            let t = ((x - x0) / (x1 - x0).max(0.0001)).clamp(0.0, 1.0);
            return y0 + (y1 - y0) * t;
        }
    }
    pts[pts.len() - 1].1
}

pub fn psu_efficiency(dc_watts: f32, rated_watts: u32, rating: PsuRating) -> f32 {
    let rated = (rated_watts.clamp(300, 2000)) as f32;
    let load = (dc_watts.max(0.0) / rated).clamp(0.0, 1.2);
    let curve: &[(f32, f32)] = match rating {
        PsuRating::Standard => &[
            (0.05, 0.72),
            (0.10, 0.78),
            (0.20, 0.82),
            (0.50, 0.85),
            (1.00, 0.82),
        ],
        // 80 PLUS Bronze 230V EU (VSP VGP750BRU PRO 750W DC-to-DC)
        PsuRating::Bronze230v => &[
            (0.05, 0.76),
            (0.10, 0.81),
            (0.20, 0.855),
            (0.50, 0.89),
            (1.00, 0.855),
        ],
        PsuRating::Gold => &[
            (0.05, 0.80),
            (0.10, 0.85),
            (0.20, 0.89),
            (0.50, 0.92),
            (1.00, 0.89),
        ],
        PsuRating::Platinum => &[
            (0.05, 0.84),
            (0.10, 0.89),
            (0.20, 0.92),
            (0.50, 0.94),
            (1.00, 0.91),
        ],
    };
    lerp_curve(load, curve).clamp(0.65, 0.96)
}

pub fn estimate_cpu_watts_fallback(cpu_usage_pct: f32) -> f32 {
    let u = (cpu_usage_pct / 100.0).clamp(0.0, 1.0);
    9.0 + 58.0 * u.powf(0.85)
}

pub fn calc_evn_vnd(
    kwh: f64,
    mode: EvnTariffMode,
    custom_vnd_per_kwh: u32,
) -> (u64, u32, &'static str) {
    let k = if kwh.is_finite() && kwh > 0.0 { kwh } else { 0.0 };
    match mode {
        EvnTariffMode::Progressive5Tier => {
            let mut rem = k;
            let mut subtotal = 0.0;
            for (span, rate) in EVN_TIERS_PRE_VAT {
                if rem <= 0.0 {
                    break;
                }
                let take = rem.min(span);
                subtotal += take * rate;
                rem -= take;
            }
            let total = (subtotal * EVN_VAT_MULT).round() as u64;
            let eff = if k > 0.001 {
                ((subtotal * EVN_VAT_MULT) / k).round() as u32
            } else {
                (EVN_TIERS_PRE_VAT[0].1 * EVN_VAT_MULT).round() as u32
            };
            (total, eff, "EVN 5 bậc (+8% VAT)")
        }
        EvnTariffMode::Tier1 => {
            let rate_f = EVN_TIERS_PRE_VAT[0].1 * EVN_VAT_MULT;
            ((k * rate_f).round() as u64, rate_f.round() as u32, "EVN Bậc 1 (+8% VAT)")
        }
        EvnTariffMode::Tier2 => {
            let rate_f = EVN_TIERS_PRE_VAT[1].1 * EVN_VAT_MULT;
            ((k * rate_f).round() as u64, rate_f.round() as u32, "EVN Bậc 2 (+8% VAT)")
        }
        EvnTariffMode::Tier3 => {
            let rate_f = EVN_TIERS_PRE_VAT[2].1 * EVN_VAT_MULT;
            ((k * rate_f).round() as u64, rate_f.round() as u32, "EVN Bậc 3 (+8% VAT)")
        }
        EvnTariffMode::Tier4 => {
            let rate_f = EVN_TIERS_PRE_VAT[3].1 * EVN_VAT_MULT;
            ((k * rate_f).round() as u64, rate_f.round() as u32, "EVN Bậc 4 (+8% VAT)")
        }
        EvnTariffMode::Tier5 => {
            let rate_f = EVN_TIERS_PRE_VAT[4].1 * EVN_VAT_MULT;
            ((k * rate_f).round() as u64, rate_f.round() as u32, "EVN Bậc 5 (+8% VAT)")
        }
        EvnTariffMode::Custom => {
            let rate = custom_vnd_per_kwh.clamp(500, 20_000);
            ((k * rate as f64).round() as u64, rate, "Giá điện tùy chỉnh")
        }
    }
}

pub fn format_day_label(ymd: &str) -> String {
    let mut parts = ymd.split('-');
    if let (Some(y), Some(m), Some(d)) = (parts.next(), parts.next(), parts.next()) {
        format!("{d}/{m}/{y}")
    } else {
        ymd.to_string()
    }
}

pub fn format_month_label(ym: &str) -> String {
    if let Some((y, m)) = ym.split_once('-') {
        format!("Tháng {m}/{y}")
    } else {
        ym.to_string()
    }
}

pub fn roll_energy_store(
    store: &mut EnergyStore,
    day_key: &str,
    month_key: &str,
    year_key: &str,
    wh_delta: f64,
) {
    // Migrate legacy store missing year_key or maps
    if store.year_key.is_empty() {
        store.year_key = store
            .month_key
            .split('-')
            .next()
            .unwrap_or(year_key)
            .to_string();
        if store.year_wh == 0.0 && store.month_wh > 0.0 {
            store.year_wh = store.month_wh;
        }
    }
    if !store.day_key.is_empty() && !store.daily_wh.contains_key(&store.day_key) {
        store.daily_wh.insert(store.day_key.clone(), store.today_wh);
    }
    if !store.month_key.is_empty() && !store.monthly_wh.contains_key(&store.month_key) {
        store
            .monthly_wh
            .insert(store.month_key.clone(), store.month_wh);
    }
    if !store.year_key.is_empty() && !store.yearly_wh.contains_key(&store.year_key) {
        store
            .yearly_wh
            .insert(store.year_key.clone(), store.year_wh);
    }

    if store.day_key != day_key {
        store.day_key = day_key.to_string();
        store.today_wh = *store.daily_wh.get(day_key).unwrap_or(&0.0);
    }
    if store.month_key != month_key {
        store.month_key = month_key.to_string();
        store.month_wh = *store.monthly_wh.get(month_key).unwrap_or(&0.0);
    }
    if store.year_key != year_key {
        store.year_key = year_key.to_string();
        store.year_wh = *store.yearly_wh.get(year_key).unwrap_or(&0.0);
    }

    if wh_delta.is_finite() && wh_delta > 0.0 && wh_delta < 50.0 {
        store.today_wh += wh_delta;
        store.month_wh += wh_delta;
        store.year_wh += wh_delta;
    }

    store.daily_wh.insert(store.day_key.clone(), store.today_wh);
    store
        .monthly_wh
        .insert(store.month_key.clone(), store.month_wh);
    store
        .yearly_wh
        .insert(store.year_key.clone(), store.year_wh);
}

/// Tiers restart every month, so a progressive year is the sum of its months.
pub fn calc_year_vnd(
    store: &EnergyStore,
    year: &str,
    kwh: f64,
    mode: EvnTariffMode,
    custom_vnd_per_kwh: u32,
) -> u64 {
    if mode == EvnTariffMode::Progressive5Tier {
        let prefix = format!("{year}-");
        let monthly_sum: u64 = store
            .monthly_wh
            .iter()
            .filter(|(mk, _)| mk.starts_with(&prefix))
            .map(|(_, &mwh)| calc_evn_vnd(mwh / 1000.0, mode, custom_vnd_per_kwh).0)
            .sum();
        if monthly_sum > 0 {
            return monthly_sum;
        }
    }
    calc_evn_vnd(kwh, mode, custom_vnd_per_kwh).0
}

pub fn build_history_lists(
    store: &EnergyStore,
    mode: EvnTariffMode,
    custom_vnd_per_kwh: u32,
) -> (
    Vec<PeriodEnergyItem>,
    Vec<PeriodEnergyItem>,
    Vec<PeriodEnergyItem>,
) {
    let daily: Vec<PeriodEnergyItem> = store
        .daily_wh
        .iter()
        .rev()
        .take(366)
        .map(|(k, &wh)| {
            let kwh = wh / 1000.0;
            let (vnd, _, _) = calc_evn_vnd(kwh, mode, custom_vnd_per_kwh);
            PeriodEnergyItem {
                key: k.clone(),
                label: format_day_label(k),
                kwh,
                vnd,
            }
        })
        .collect();

    let monthly: Vec<PeriodEnergyItem> = store
        .monthly_wh
        .iter()
        .rev()
        .take(24)
        .map(|(k, &wh)| {
            let kwh = wh / 1000.0;
            let (vnd, _, _) = calc_evn_vnd(kwh, mode, custom_vnd_per_kwh);
            PeriodEnergyItem {
                key: k.clone(),
                label: format_month_label(k),
                kwh,
                vnd,
            }
        })
        .collect();

    let yearly: Vec<PeriodEnergyItem> = store
        .yearly_wh
        .iter()
        .rev()
        .take(10)
        .map(|(k, &wh)| {
            let kwh = wh / 1000.0;
            let vnd = calc_year_vnd(store, k, kwh, mode, custom_vnd_per_kwh);
            PeriodEnergyItem {
                key: k.clone(),
                label: format!("Năm {k}"),
                kwh,
                vnd,
            }
        })
        .collect();

    (daily, monthly, yearly)
}

impl EnergyStore {
    pub fn empty(day_key: &str, month_key: &str, year_key: &str) -> Self {
        Self {
            day_key: day_key.to_string(),
            month_key: month_key.to_string(),
            year_key: year_key.to_string(),
            today_wh: 0.0,
            month_wh: 0.0,
            year_wh: 0.0,
            daily_wh: BTreeMap::new(),
            monthly_wh: BTreeMap::new(),
            yearly_wh: BTreeMap::new(),
        }
    }

    fn parse(bytes: &[u8]) -> Option<Self> {
        let store: Self = serde_json::from_slice(bytes).ok()?;
        let sane = |v: f64| v.is_finite() && v >= 0.0;
        let maps = [&store.daily_wh, &store.monthly_wh, &store.yearly_wh];
        (sane(store.today_wh)
            && sane(store.month_wh)
            && sane(store.year_wh)
            && maps.iter().all(|m| m.values().all(|&v| sane(v))))
        .then_some(store)
    }
}

/// What happened while loading, so the user can be told when it matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadHealth {
    Fine,
    /// The file was damaged and the backup took over.
    Restored,
    /// Both were damaged. They are kept on disk next to the new file.
    Lost,
    /// Windows would not let us read the file. Saving stays off so it cannot be overwritten.
    Locked,
}

pub fn energy_backup_path(path: &Path) -> PathBuf {
    path.with_file_name("energy.backup.json")
}

pub fn load_energy_store(
    path: &Path,
    day_key: &str,
    month_key: &str,
    year_key: &str,
) -> (EnergyStore, LoadHealth) {
    let backup = energy_backup_path(path);
    let from_backup = || match read_patiently(&backup) {
        ReadOutcome::Bytes(b) => EnergyStore::parse(&b),
        _ => None,
    };
    let (found, health) = match read_patiently(path) {
        ReadOutcome::Bytes(bytes) => match EnergyStore::parse(&bytes) {
            Some(store) => (Some(store), LoadHealth::Fine),
            None => {
                let restored = from_backup();
                if !quarantine(path) {
                    (restored, LoadHealth::Locked)
                } else if restored.is_some() {
                    (restored, LoadHealth::Restored)
                } else {
                    if backup.exists() {
                        quarantine(&backup);
                    }
                    (None, LoadHealth::Lost)
                }
            }
        },
        ReadOutcome::Missing => match from_backup() {
            Some(store) => (Some(store), LoadHealth::Restored),
            None => (None, LoadHealth::Fine),
        },
        ReadOutcome::Unreadable => (from_backup(), LoadHealth::Locked),
    };
    let mut store = found.unwrap_or_else(|| EnergyStore::empty(day_key, month_key, year_key));
    roll_energy_store(&mut store, day_key, month_key, year_key, 0.0);
    (store, health)
}

pub fn save_energy_store(path: &Path, store: &EnergyStore) -> Result<(), String> {
    // The previous good version becomes the backup. A damaged one never does.
    if let Ok(old) = std::fs::read(path) {
        if EnergyStore::parse(&old).is_some() {
            let _ = write_atomic(&energy_backup_path(path), &old);
        }
    }
    let json = serde_json::to_string_pretty(store).map_err(|e| e.to_string())?;
    write_atomic(path, json.as_bytes())
}

/// Copies the history aside before the user clears it.
pub fn keep_energy_before_reset(path: &Path) -> Result<(), String> {
    keep_copy(path, "truoc-khi-xoa")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rapl_energy_unit_and_32bit_wraparound() {
        let msr_606: u64 = 14u64 << 8;
        let unit = rapl_energy_unit_joules(msr_606).unwrap();
        assert!((unit - (1.0 / 16384.0)).abs() < 1e-9);

        let prev = u32::MAX - 10_000;
        let curr = prev.wrapping_add(327_680);
        let watts = rapl_power_watts(prev, curr, unit, 1.0).unwrap();
        assert!((watts - 20.0).abs() < 0.05, "got {watts}");
        assert_eq!(rapl_power_watts(prev, curr, unit, 0.0), None);
    }

    #[test]
    fn test_vsp_750w_bronze_230v_efficiency_curve() {
        let eff_10 = psu_efficiency(75.0, 750, PsuRating::Bronze230v);
        let eff_50 = psu_efficiency(375.0, 750, PsuRating::Bronze230v);
        assert!(eff_10 > 0.78 && eff_10 < 0.84, "eff_10={eff_10}");
        assert!(eff_50 > 0.87 && eff_50 < 0.91, "eff_50={eff_50}");
        assert!(eff_50 > eff_10);
    }

    #[test]
    fn test_evn_2026_5tier_and_marginal_tier_with_vat() {
        let (vnd_10, rate, _) = calc_evn_vnd(10.0, EvnTariffMode::Tier3, 3000);
        assert_eq!(rate, 3126);
        assert_eq!(vnd_10, 31_255);

        let (vnd_prog, _, _) = calc_evn_vnd(150.0, EvnTariffMode::Progressive5Tier, 3000);
        assert_eq!(vnd_prog, 328_914);
    }

    #[test]
    fn test_energy_store_rollover_day_month_and_year_history() {
        let mut st = EnergyStore {
            day_key: "2026-12-20".into(),
            month_key: "2026-12".into(),
            year_key: "2026".into(),
            today_wh: 500.0,
            month_wh: 12_000.0,
            year_wh: 100_000.0,
            daily_wh: BTreeMap::from([("2026-12-20".into(), 500.0)]),
            monthly_wh: BTreeMap::from([("2026-11".into(), 18_000.0), ("2026-12".into(), 12_000.0)]),
            yearly_wh: BTreeMap::from([("2026".into(), 100_000.0)]),
        };
        roll_energy_store(&mut st, "2026-12-21", "2026-12", "2026", 10.0);
        assert!((st.today_wh - 10.0).abs() < 0.01);
        assert!((st.month_wh - 12_010.0).abs() < 0.01);
        assert!((st.year_wh - 100_010.0).abs() < 0.01);
        assert_eq!(st.daily_wh.get("2026-12-20"), Some(&500.0));
        assert_eq!(st.daily_wh.get("2026-12-21"), Some(&10.0));

        // New year preserves 2026 history and starts 2027 fresh
        roll_energy_store(&mut st, "2027-01-01", "2027-01", "2027", 25.0);
        assert!((st.today_wh - 25.0).abs() < 0.01);
        assert!((st.month_wh - 25.0).abs() < 0.01);
        assert!((st.year_wh - 25.0).abs() < 0.01);

        let (daily, monthly, yearly) = build_history_lists(&st, EvnTariffMode::Tier3, 3126);
        assert_eq!(daily[0].label, "01/01/2027");
        assert_eq!(daily[1].label, "21/12/2026");
        assert_eq!(daily[2].label, "20/12/2026");
        assert_eq!(monthly[0].label, "Tháng 01/2027");
        assert_eq!(monthly[1].label, "Tháng 12/2026");
        assert_eq!(yearly[0].label, "Năm 2027");
        assert_eq!(yearly[1].label, "Năm 2026");
        assert!((yearly[1].kwh - 100.01).abs() < 0.01);
    }

    const KEYS: (&str, &str, &str) = ("2026-12-24", "2026-12", "2026");

    fn store_with(wh: f64) -> EnergyStore {
        let mut st = EnergyStore::empty(KEYS.0, KEYS.1, KEYS.2);
        roll_energy_store(&mut st, KEYS.0, KEYS.1, KEYS.2, wh);
        st
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn damaged_history_is_restored_from_the_backup_and_kept_aside() {
        for damage in [&b""[..], b"{broken", &[0u8; 200], br#"{"day_key":"x","month_key":"x","today_wh":-5,"month_wh":0}"#] {
            let dir = crate::storage::test_dir("energy_restore");
            let path = dir.join("energy.json");
            save_energy_store(&path, &store_with(40.0)).unwrap();
            save_energy_store(&path, &store_with(41.0)).unwrap();
            std::fs::write(&path, damage).unwrap();

            let (st, health) = load_energy_store(&path, KEYS.0, KEYS.1, KEYS.2);
            assert_eq!(health, LoadHealth::Restored);
            assert_eq!(st.month_wh, 40.0);
            assert!(files(&dir).iter().any(|f| f.starts_with("energy.hong-")));
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn when_backup_is_damaged_too_nothing_is_deleted() {
        let dir = crate::storage::test_dir("energy_lost");
        let path = dir.join("energy.json");
        std::fs::write(&path, "bad").unwrap();
        std::fs::write(energy_backup_path(&path), "bad too").unwrap();
        let (st, health) = load_energy_store(&path, KEYS.0, KEYS.1, KEYS.2);
        assert_eq!((st.month_wh, health), (0.0, LoadHealth::Lost));
        save_energy_store(&path, &st).unwrap();
        assert_eq!(files(&dir).iter().filter(|f| f.contains("hong-")).count(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_from_version_1_2_5_loads_unchanged() {
        let dir = crate::storage::test_dir("energy_old");
        let path = dir.join("energy.json");
        std::fs::write(&path, r#"{"day_key":"2026-12-24","month_key":"2026-12","year_key":"2026","today_wh":120.5,"month_wh":4000.0,"year_wh":4000.0,"daily_wh":{"2026-12-24":120.5},"monthly_wh":{"2026-12":4000.0},"yearly_wh":{"2026":4000.0}}"#).unwrap();
        let (st, health) = load_energy_store(&path, KEYS.0, KEYS.1, KEYS.2);
        assert_eq!((st.today_wh, st.month_wh, health), (120.5, 4000.0, LoadHealth::Fine));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn first_start_is_not_reported_as_a_problem() {
        let dir = crate::storage::test_dir("energy_first");
        let (st, health) = load_energy_store(&dir.join("energy.json"), KEYS.0, KEYS.1, KEYS.2);
        assert_eq!((st.month_wh, health), (0.0, LoadHealth::Fine));
        let _ = std::fs::remove_dir_all(dir);
    }
}

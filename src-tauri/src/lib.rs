pub mod autostart;
pub mod config;
pub mod sensor_host;
pub mod sensors;
pub mod storage;
pub mod taskbar;
pub mod tray;
pub mod updater;
pub mod winutil;

use crate::config::{default_config_path, load_config, sanitize, save_config, AppConfig};
use crate::sensors::cpu_temp::CpuTempSource;
use crate::sensors::cpu_usage::{read_cpu_brand_name, CpuUsageProvider};
use crate::sensors::gpu_amd::AmdAdlGpuProvider;
use crate::sensors::gpu_nvml::{GpuProvider, NullGpuProvider, NvmlGpuProvider};
use crate::sensors::power::{
    build_history_lists, calc_evn_vnd, calc_year_vnd, estimate_cpu_watts_fallback,
    keep_energy_before_reset, load_energy_store, local_date_keys, psu_efficiency,
    roll_energy_store, save_energy_store, EnergyHistory, EnergyStore, LoadHealth, PowerMetrics,
};
use crate::sensors::ram::read_ram_metrics;
use crate::sensors::{CpuMetrics, GpuMetrics, GpuStatus, TelemetrySnapshot, TempStatus};
use crate::taskbar::dock::{
    apply_bar_window_styles, apply_flyout_window_styles, compute_current_bar_placement,
    compute_flyout_rect, ensure_bar_above_taskbar, is_bar_window_visible, position_bar_hwnd,
    position_flyout_hwnd, query_primary_monitor_and_work_area, spawn_taskbar_zorder_guard,
    sync_bar_zorder_state, BarPlacement, PixelRect,
};
use crate::taskbar::fullscreen::is_primary_fullscreen;
use crate::taskbar::theme::resolve_is_dark_theme;
use serde::Serialize;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;

struct InstanceGuard(Mutex<Option<isize>>);

impl InstanceGuard {
    fn acquire() -> Option<Self> {
        unsafe {
            let h = CreateMutexW(None, false, w!("Local\\PulseBar_SingleInstance_Mutex")).ok()?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(h);
                return None;
            }
            Some(Self(Mutex::new(Some(h.0 as isize))))
        }
    }

    fn is_released(&self) -> bool {
        self.0.lock().map(|g| g.is_none()).unwrap_or(true)
    }

    fn release(&self) {
        if let Ok(mut guard) = self.0.lock() {
            if let Some(raw) = guard.take() {
                unsafe {
                    let _ = CloseHandle(HANDLE(raw as *mut _));
                }
            }
        }
    }
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        self.release();
    }
}

pub const BAR_WIDTH_LOGICAL: i32 = 228;
pub const BAR_HEIGHT_LOGICAL: i32 = 40;
pub const FLYOUT_WIDTH_LOGICAL: i32 = 392;
pub const FLYOUT_HEIGHT_LOGICAL: i32 = 540;

#[derive(Debug, Clone, Serialize)]
struct VisibilityPayload {
    window: &'static str,
    visible: bool,
}

struct SensorEngine {
    cpu_name: String,
    cpu_usage: CpuUsageProvider,
    cpu_temp: CpuTempSource,
    gpu: Box<dyn GpuProvider>,
    energy_path: PathBuf,
    energy: EnergyStore,
    /// Off while the history file could not be read, so it cannot be overwritten with less.
    can_save: bool,
    last_energy_ts: Instant,
    last_energy_save_ts: Instant,
    recent: RecentLoad,
}

/// Load of the last readings in percent, oldest first, for the small charts.
#[derive(Debug, Clone, Default, Serialize)]
struct RecentLoad {
    cpu: VecDeque<f32>,
    ram: VecDeque<f32>,
    gpu: VecDeque<f32>,
}

impl RecentLoad {
    const CAPACITY: usize = 60;

    fn push(&mut self, cpu: f32, ram: f32, gpu: Option<f32>) {
        for (list, value) in
            [(&mut self.cpu, cpu), (&mut self.ram, ram), (&mut self.gpu, gpu.unwrap_or(0.0))]
        {
            if list.len() == Self::CAPACITY {
                list.pop_front();
            }
            list.push_back((value * 10.0).round() / 10.0);
        }
    }
}

fn create_gpu_provider() -> Box<dyn GpuProvider> {
    if let Some(nvml) = NvmlGpuProvider::try_new() {
        return Box::new(nvml);
    }
    if let Some(amd) = AmdAdlGpuProvider::try_new() {
        return Box::new(amd);
    }
    Box::new(NullGpuProvider)
}

impl SensorEngine {
    fn new(energy_path: PathBuf) -> (Self, LoadHealth) {
        let gpu = create_gpu_provider();
        let (day_key, month_key, year_key) = local_date_keys();
        let (energy, health) = load_energy_store(&energy_path, &day_key, &month_key, &year_key);
        let now = Instant::now();
        let engine = Self {
            cpu_name: read_cpu_brand_name(),
            cpu_usage: CpuUsageProvider::new(),
            cpu_temp: CpuTempSource::new(),
            gpu,
            energy_path,
            energy,
            can_save: health != LoadHealth::Locked,
            last_energy_ts: now,
            last_energy_save_ts: now,
            recent: RecentLoad::default(),
        };
        (engine, health)
    }

    fn sample(&mut self, cfg: &AppConfig) -> TelemetrySnapshot {
        let temp = self.cpu_temp.sample();
        let cpu_usage = self.cpu_usage.sample();
        let cpu = CpuMetrics {
            name: self.cpu_name.clone(),
            usage_pct: cpu_usage,
            temp_c: temp.package_temp_c,
            max_core_temp_c: temp.max_core_temp_c,
            temp_status: temp.status,
        };
        let ram = read_ram_metrics();
        let gpu = self.gpu.sample();
        self.recent.push(cpu_usage, ram.usage_pct, gpu.usage_pct);

        let (cpu_w, cpu_measured) = match temp.package_power_w {
            Some(w) => (w, true),
            None => (estimate_cpu_watts_fallback(cpu_usage), false),
        };
        let gpu_w = gpu.power_w.unwrap_or(0.0).max(0.0);
        let dram_w = temp.dram_power_w;
        // Include ~4.5W DDR estimate inside DC base when DRAM RAPL isn't reported separately
        let base_w = cfg.base_system_w as f32 + if dram_w.is_some() { 0.0 } else { 4.5 };
        let dc_total_w = cpu_w + gpu_w + dram_w.unwrap_or(0.0) + base_w;
        let eff = psu_efficiency(dc_total_w, cfg.psu_watts, cfg.psu_rating);
        let wall_w = dc_total_w / eff;

        let now = Instant::now();
        let dt_sec = now.duration_since(self.last_energy_ts).as_secs_f64().min(10.0);
        self.last_energy_ts = now;
        let wh_delta = (wall_w as f64) * (dt_sec / 3600.0);
        let (day_key, month_key, year_key) = local_date_keys();
        roll_energy_store(&mut self.energy, &day_key, &month_key, &year_key, wh_delta);

        if now.duration_since(self.last_energy_save_ts) >= Duration::from_secs(60) {
            self.flush_energy();
        }

        let today_kwh = self.energy.today_wh / 1000.0;
        let month_kwh = self.energy.month_wh / 1000.0;
        let year_kwh = self.energy.year_wh / 1000.0;
        let (today_vnd, eff_rate, tariff_label) =
            calc_evn_vnd(today_kwh, cfg.evn_tariff, cfg.custom_vnd_per_kwh);
        let (month_vnd, _, _) = calc_evn_vnd(month_kwh, cfg.evn_tariff, cfg.custom_vnd_per_kwh);
        let year_vnd = calc_year_vnd(
            &self.energy,
            &self.energy.year_key,
            year_kwh,
            cfg.evn_tariff,
            cfg.custom_vnd_per_kwh,
        );

        let power = PowerMetrics {
            cpu_w,
            cpu_measured,
            gpu_w,
            dram_w,
            base_w,
            dc_total_w,
            wall_w,
            psu_efficiency_pct: eff * 100.0,
            today_kwh,
            month_kwh,
            year_kwh,
            today_vnd,
            month_vnd,
            year_vnd,
            effective_vnd_per_kwh: eff_rate,
            tariff_label: tariff_label.to_string(),
        };

        TelemetrySnapshot {
            timestamp_ms: now_ms(),
            cpu,
            ram,
            gpu,
            power,
        }
    }

    fn flush_energy(&mut self) {
        if self.can_save {
            let _ = save_energy_store(&self.energy_path, &self.energy);
        }
        self.last_energy_save_ts = Instant::now();
    }

    fn reset_energy(&mut self) -> Result<(), String> {
        self.flush_energy();
        keep_energy_before_reset(&self.energy_path)?;
        let (day_key, month_key, year_key) = local_date_keys();
        self.energy = EnergyStore::empty(&day_key, &month_key, &year_key);
        self.can_save = true;
        self.flush_energy();
        Ok(())
    }

    fn recheck(&mut self, cfg: &AppConfig) -> TelemetrySnapshot {
        self.cpu_temp.recheck();
        if self.gpu.sample().status == GpuStatus::Unavailable {
            self.gpu = create_gpu_provider();
        }
        self.sample(cfg)
    }
}

pub struct AppState {
    config_path: PathBuf,
    config: Mutex<AppConfig>,
    latest: Mutex<TelemetrySnapshot>,
    engine: Mutex<SensorEngine>,
    instance_guard: InstanceGuard,
    bar_user_hidden: AtomicBool,
    bar_visible: AtomicBool,
    flyout_visible: AtomicBool,
    last_flyout_hide_ms: AtomicU64,
    last_bar_rect: Mutex<Option<PixelRect>>,
    last_theme_dark: AtomicBool,
    /// Set while an update takes over: nothing may touch windows or data files any more.
    handing_over: AtomicBool,
    last_update_check: Mutex<Option<(Instant, updater::UpdateStatus)>>,
    /// One message about damaged files, shown when the panel opens for the first time.
    startup_notice: Mutex<Option<String>>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn initial_placeholder_snapshot() -> TelemetrySnapshot {
    TelemetrySnapshot {
        timestamp_ms: now_ms(),
        cpu: CpuMetrics {
            name: read_cpu_brand_name(),
            usage_pct: 0.0,
            temp_c: None,
            max_core_temp_c: None,
            temp_status: TempStatus::Waiting,
        },
        ram: read_ram_metrics(),
        gpu: GpuMetrics {
            name: "GPU".to_string(),
            usage_pct: None,
            temp_c: None,
            vram_used_mb: None,
            vram_total_mb: None,
            power_w: None,
            fan_pct: None,
            status: GpuStatus::Unavailable,
        },
        power: PowerMetrics {
            cpu_w: 0.0,
            cpu_measured: false,
            gpu_w: 0.0,
            dram_w: None,
            base_w: 28.0,
            dc_total_w: 28.0,
            wall_w: 35.0,
            psu_efficiency_pct: 81.0,
            today_kwh: 0.0,
            month_kwh: 0.0,
            year_kwh: 0.0,
            today_vnd: 0,
            month_vnd: 0,
            year_vnd: 0,
            effective_vnd_per_kwh: 3126,
            tariff_label: "EVN Bậc 3 (+8% VAT)".to_string(),
        },
    }
}

fn emit_visibility(app: &AppHandle, window: &'static str, visible: bool) {
    let _ = app.emit("visibility-changed", VisibilityPayload { window, visible });
}

pub fn hide_flyout_impl(app: &AppHandle) {
    let state = app.state::<Arc<AppState>>();
    if state.flyout_visible.swap(false, Ordering::SeqCst) {
        state.last_flyout_hide_ms.store(now_ms(), Ordering::SeqCst);
        if let Some(win) = app.get_webview_window("flyout") {
            let _ = win.hide();
        }
        emit_visibility(app, "flyout", false);
    }
}

pub fn toggle_flyout_impl(app: &AppHandle, force_open: Option<bool>) {
    let state = app.state::<Arc<AppState>>();
    let currently_open = state.flyout_visible.load(Ordering::SeqCst);

    if let Some(false) = force_open {
        hide_flyout_impl(app);
        return;
    }

    if currently_open && force_open.is_none() {
        hide_flyout_impl(app);
        return;
    }

    // Prevent immediate reopen if blur just hid the flyout when clicking the bar
    if force_open.is_none() {
        let elapsed = now_ms().saturating_sub(state.last_flyout_hide_ms.load(Ordering::SeqCst));
        if elapsed < 220 {
            return;
        }
    }

    let Some(flyout) = app.get_webview_window("flyout") else {
        return;
    };

    if let Some((_mon, work, scale)) = query_primary_monitor_and_work_area() {
        let bar_rect = state
            .last_bar_rect
            .lock()
            .ok()
            .and_then(|g| *g)
            .unwrap_or(PixelRect {
                left: work.right - 260,
                top: work.bottom,
                right: work.right - 32,
                bottom: work.bottom + 40,
            });
        let fw = ((FLYOUT_WIDTH_LOGICAL as f32) * scale).round() as i32;
        let fh = ((FLYOUT_HEIGHT_LOGICAL as f32) * scale).round() as i32;
        let gap = (10.0 * scale).round() as i32;
        let rect = compute_flyout_rect(bar_rect, work, fw, fh, gap);
        if let Ok(hwnd) = flyout.hwnd() {
            let dark = state.last_theme_dark.load(Ordering::SeqCst);
            apply_flyout_window_styles(hwnd.0 as isize, dark);
            position_flyout_hwnd(hwnd.0 as isize, rect);
        }
    }

    let _ = flyout.show();
    let _ = flyout.set_focus();
    state.flyout_visible.store(true, Ordering::SeqCst);
    // The panel got no readings while it was hidden.
    if let Ok(latest) = state.latest.lock() {
        let _ = app.emit_to("flyout", "telemetry-update", &*latest);
    }
    emit_visibility(app, "flyout", true);
}

pub fn open_flyout_settings_impl(app: &AppHandle) {
    toggle_flyout_impl(app, Some(true));
    let _ = app.emit("open-settings", ());
}

fn collect_own_hwnds(app: &AppHandle) -> Vec<isize> {
    let mut hwnds = Vec::with_capacity(2);
    for label in ["bar", "flyout"] {
        if let Some(h) = app
            .get_webview_window(label)
            .and_then(|w| w.hwnd().ok())
            .map(|h| h.0 as isize)
        {
            hwnds.push(h);
        }
    }
    hwnds
}

pub fn reanchor_bar_impl(app: &AppHandle) {
    let state = app.state::<Arc<AppState>>();
    let nudge = state.config.lock().map(|c| c.nudge_px).unwrap_or(0);
    let user_hidden = state.bar_user_hidden.load(Ordering::SeqCst);
    let own_hwnds = collect_own_hwnds(app);
    let fullscreen = is_primary_fullscreen(&own_hwnds);
    let Some(bar) = app.get_webview_window("bar") else {
        return;
    };
    let Ok(hwnd) = bar.hwnd() else { return };
    if let Some(placed) =
        compute_current_bar_placement(BAR_WIDTH_LOGICAL, BAR_HEIGHT_LOGICAL, nudge)
    {
        if let Ok(mut guard) = state.last_bar_rect.lock() {
            *guard = Some(placed.rect);
        }
        let hide = user_hidden || fullscreen || !placed.visible;
        position_bar_hwnd(hwnd.0 as isize, placed, hide);
        let vis = !hide;
        sync_bar_zorder_state(hwnd.0 as isize, vis);
        if state.bar_visible.swap(vis, Ordering::SeqCst) != vis {
            emit_visibility(app, "bar", vis);
        }
    } else {
        let _ = bar.hide();
        sync_bar_zorder_state(hwnd.0 as isize, false);
        if state.bar_visible.swap(false, Ordering::SeqCst) {
            emit_visibility(app, "bar", false);
        }
    }
}

pub fn toggle_bar_visibility_impl(app: &AppHandle) {
    let state = app.state::<Arc<AppState>>();
    let next_hidden = !state.bar_user_hidden.load(Ordering::SeqCst);
    state.bar_user_hidden.store(next_hidden, Ordering::SeqCst);
    if next_hidden {
        hide_flyout_impl(app);
    }
    reanchor_bar_impl(app);
}

#[tauri::command]
fn get_snapshot(state: tauri::State<'_, Arc<AppState>>) -> TelemetrySnapshot {
    state
        .latest
        .lock()
        .map(|s| s.clone())
        .unwrap_or_else(|_| initial_placeholder_snapshot())
}

#[tauri::command]
fn get_config(state: tauri::State<'_, Arc<AppState>>) -> AppConfig {
    state
        .config
        .lock()
        .map(|c| c.clone())
        .unwrap_or_default()
}

#[tauri::command(async)]
fn update_config(
    app: AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
    cfg: AppConfig,
) -> Result<AppConfig, String> {
    let mut clean = sanitize(cfg);
    let prev_autostart = state.config.lock().map(|c| c.autostart).unwrap_or(false);

    if clean.autostart != prev_autostart {
        let exe_path = std::env::current_exe()
            .map_err(|e| format!("Không xác định được đường dẫn ứng dụng: {e}"))?;
        let actual = autostart::set_enabled(clean.autostart, &exe_path)?;
        clean.autostart = actual;
    }

    save_config(&state.config_path, &clean)?;
    if let Ok(mut guard) = state.config.lock() {
        *guard = clean.clone();
    }

    let dark = resolve_is_dark_theme(clean.theme);
    state.last_theme_dark.store(dark, Ordering::SeqCst);
    if let Some(flyout) = app.get_webview_window("flyout") {
        if let Ok(hwnd) = flyout.hwnd() {
            apply_flyout_window_styles(hwnd.0 as isize, dark);
        }
    }
    let _ = app.emit("theme-changed", dark);
    let _ = app.emit("config-updated", &clean);
    reanchor_bar_impl(&app);

    Ok(clean)
}

#[tauri::command]
fn get_theme_is_dark(state: tauri::State<'_, Arc<AppState>>) -> bool {
    state.last_theme_dark.load(Ordering::SeqCst)
}

#[tauri::command]
fn toggle_flyout(app: AppHandle) {
    toggle_flyout_impl(&app, None);
}

#[tauri::command]
fn hide_flyout(app: AppHandle) {
    hide_flyout_impl(&app);
}

pub fn flush_energy_impl(app: &AppHandle) {
    let state = app.state::<Arc<AppState>>();
    if let Ok(mut eng) = state.engine.lock() {
        eng.flush_energy();
    };
}

#[tauri::command(async)]
fn recheck_sensors(app: AppHandle, state: tauri::State<'_, Arc<AppState>>) -> TelemetrySnapshot {
    let cfg = state.config.lock().map(|c| c.clone()).unwrap_or_default();
    let snap = state
        .engine
        .lock()
        .map(|mut e| e.recheck(&cfg))
        .unwrap_or_else(|_| initial_placeholder_snapshot());
    if let Ok(mut latest) = state.latest.lock() {
        *latest = snap.clone();
    }
    let _ = app.emit("telemetry-update", &snap);
    snap
}

#[tauri::command(async)]
fn reset_energy_stats(
    app: AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
) -> Result<TelemetrySnapshot, String> {
    let cfg = state.config.lock().map(|c| c.clone()).unwrap_or_default();
    let snap = {
        let mut engine = state.engine.lock().map_err(|_| "Ứng dụng đang bận, hãy thử lại.")?;
        engine.reset_energy()?;
        engine.sample(&cfg)
    };
    if let Ok(mut latest) = state.latest.lock() {
        *latest = snap.clone();
    }
    let _ = app.emit("telemetry-update", &snap);
    Ok(snap)
}

#[tauri::command(async)]
fn get_energy_history(state: tauri::State<'_, Arc<AppState>>) -> EnergyHistory {
    let cfg = state.config.lock().map(|c| c.clone()).unwrap_or_default();
    let Ok(engine) = state.engine.lock() else {
        return EnergyHistory::default();
    };
    let (daily, monthly, yearly) =
        build_history_lists(&engine.energy, cfg.evn_tariff, cfg.custom_vnd_per_kwh);
    EnergyHistory { daily, monthly, yearly }
}

#[tauri::command(async)]
fn get_recent_load(state: tauri::State<'_, Arc<AppState>>) -> RecentLoad {
    state.engine.lock().map(|e| e.recent.clone()).unwrap_or_default()
}

#[tauri::command]
fn take_startup_notice(state: tauri::State<'_, Arc<AppState>>) -> Option<String> {
    state.startup_notice.lock().ok().and_then(|mut n| n.take())
}

/// Installs or removes the small elevated reader. Windows asks for permission once.
#[tauri::command(async)]
fn set_cpu_sensor(app: AppHandle, enabled: bool) -> Result<(), String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("Không xác định được đường dẫn ứng dụng: {e}"))?;
    let result = if enabled { sensor_host::install(&exe) } else { sensor_host::remove(&exe) };
    // The permission dialog takes the focus, which closes the panel. Bring it back.
    toggle_flyout_impl(&app, Some(true));
    result
}

#[tauri::command]
fn get_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[tauri::command]
fn is_cpu_sensor_installed() -> bool {
    sensor_host::is_installed()
}

#[tauri::command]
fn show_bar_context_menu(app: AppHandle) -> Result<(), String> {
    let menu = tray::build_context_menu(&app).map_err(|e| e.to_string())?;
    if let Some(bar) = app.get_webview_window("bar") {
        bar.popup_menu(&menu).map_err(|e| e.to_string())?;
    }
    Ok(())
}

const UPDATE_CHECK_EVERY: Duration = Duration::from_secs(6 * 3600);
const UPDATE_RETRY_AFTER: Duration = Duration::from_secs(15 * 60);

/// Opening the panel asks this often, GitHub is asked at most every few hours.
#[tauri::command(async)]
fn check_update(state: tauri::State<'_, Arc<AppState>>, force: bool) -> updater::UpdateStatus {
    if !force {
        if let Some((at, st)) = state.last_update_check.lock().ok().and_then(|g| g.clone()) {
            let keep = match st.state {
                updater::UpdateState::Failed => UPDATE_RETRY_AFTER,
                _ => UPDATE_CHECK_EVERY,
            };
            if at.elapsed() < keep {
                return st;
            }
        }
    }
    let status = updater::status_from(env!("CARGO_PKG_VERSION"), &updater::fetch_manifest());
    if let Ok(mut last) = state.last_update_check.lock() {
        *last = Some((Instant::now(), status.clone()));
    }
    status
}

#[tauri::command(async)]
fn apply_update(app: AppHandle, state: tauri::State<'_, Arc<AppState>>) -> Result<(), String> {
    if state.handing_over.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let prepared = (|| {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let manifest = updater::fetch_manifest()?;
        if !updater::is_newer(env!("CARGO_PKG_VERSION"), &manifest.version) {
            return Err("Bạn đang dùng bản mới nhất.".to_string());
        }
        let mut last_pct = 0;
        let bytes = updater::download(&manifest, |done, total| {
            let pct = (done * 100).checked_div(total).unwrap_or(0);
            if pct != last_pct {
                last_pct = pct;
                let _ = app.emit("update-progress", pct);
            }
        })?;
        updater::replace_exe(&exe, &bytes)?;
        Ok(exe)
    })();
    let exe = match prepared {
        Ok(exe) => exe,
        Err(e) => {
            state.handing_over.store(false, Ordering::SeqCst);
            return Err(e);
        }
    };
    hand_over(app.clone(), Arc::clone(&state), exe);
    Ok(())
}

/// Clears everything the new version needs for itself, starts it and leaves.
fn hand_over(app: AppHandle, state: Arc<AppState>, exe: PathBuf) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(700));
        if let Ok(mut engine) = state.engine.lock() {
            engine.flush_energy();
            engine.can_save = false;
        }
        for label in ["flyout", "bar"] {
            if let Some(win) = app.get_webview_window(label) {
                let _ = win.destroy();
            }
        }
        let _ = app.remove_tray_by_id(tray::TRAY_ID);
        // Two versions must not share one running WebView2, give it time to close.
        std::thread::sleep(Duration::from_millis(1500));
        state.instance_guard.release();
        updater::launch_and_watch(&exe);
        app.exit(0);
    });
}

#[tauri::command]
fn open_energy_folder(state: tauri::State<'_, Arc<AppState>>) -> Result<(), String> {
    if let Some(dir) = state.config_path.parent() {
        winutil::open_with_shell(&dir.to_string_lossy())?;
    }
    Ok(())
}

#[tauri::command]
fn open_pawnio_website() -> Result<(), String> {
    winutil::open_with_shell("https://pawnio.eu")
}

#[tauri::command]
fn reanchor_bar(app: AppHandle) {
    reanchor_bar_impl(&app);
}

#[tauri::command]
fn toggle_bar_visibility(app: AppHandle) {
    toggle_bar_visibility_impl(&app);
}

#[tauri::command]
fn exit_app(app: AppHandle) {
    flush_energy_impl(&app);
    app.exit(0);
}

fn spawn_background_loops(app: AppHandle, state: Arc<AppState>) {
    // 1) Telemetry & continuous energy integration loop
    let app_t = app.clone();
    let state_t = Arc::clone(&state);
    std::thread::spawn(move || loop {
        if state_t.handing_over.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(200));
            continue;
        }
        let cfg = state_t.config.lock().map(|c| c.clone()).unwrap_or_default();
        let interval_ms = cfg.refresh_ms.max(500);

        // Always sample so Wh/kWh electricity accumulation stays accurate even during fullscreen games
        if let Ok(mut eng) = state_t.engine.lock() {
            let snap = eng.sample(&cfg);
            if let Ok(mut latest) = state_t.latest.lock() {
                *latest = snap.clone();
            }
            // A hidden window does not need to be woken up every second.
            for (label, visible) in
                [("bar", &state_t.bar_visible), ("flyout", &state_t.flyout_visible)]
            {
                if visible.load(Ordering::SeqCst) {
                    let _ = app_t.emit_to(label, "telemetry-update", &snap);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(interval_ms));
    });

    // 2) Taskbar dock + fullscreen + theme watcher loop
    let app_d = app;
    let state_d = state;
    std::thread::spawn(move || {
        let mut last_placement: Option<BarPlacement> = None;
        let mut was_fullscreen = false;
        let mut tick_count: u64 = 0;

        loop {
            if state_d.handing_over.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(300));
                continue;
            }
            tick_count = tick_count.wrapping_add(1);
            let mut own_hwnds = Vec::with_capacity(2);
            let bar_hwnd = app_d
                .get_webview_window("bar")
                .and_then(|w| w.hwnd().ok())
                .map(|h| h.0 as isize);
            let fly_hwnd = app_d
                .get_webview_window("flyout")
                .and_then(|w| w.hwnd().ok())
                .map(|h| h.0 as isize);
            if let Some(h) = bar_hwnd {
                own_hwnds.push(h);
            }
            if let Some(h) = fly_hwnd {
                own_hwnds.push(h);
            }

            let fullscreen = is_primary_fullscreen(&own_hwnds);
            let user_hidden = state_d.bar_user_hidden.load(Ordering::SeqCst);
            let nudge = state_d.config.lock().map(|c| c.nudge_px).unwrap_or(0);

            if fullscreen && !was_fullscreen {
                hide_flyout_impl(&app_d);
            }
            was_fullscreen = fullscreen;

            if let (Some(hwnd), Some(placed)) = (
                bar_hwnd,
                compute_current_bar_placement(BAR_WIDTH_LOGICAL, BAR_HEIGHT_LOGICAL, nudge),
            ) {
                let hide = fullscreen || user_hidden || !placed.visible;
                let changed = last_placement != Some(placed);
                let prev_vis = state_d.bar_visible.load(Ordering::SeqCst);
                let next_vis = !hide;

                sync_bar_zorder_state(hwnd, next_vis);

                if changed || prev_vis != next_vis || (next_vis && !is_bar_window_visible(hwnd)) {
                    if let Ok(mut guard) = state_d.last_bar_rect.lock() {
                        *guard = Some(placed.rect);
                    }
                    position_bar_hwnd(hwnd, placed, hide);
                    last_placement = Some(placed);
                } else if next_vis {
                    // Only re-assert Z-order (without moving/resizing/repainting) if actually buried
                    let _ = ensure_bar_above_taskbar(hwnd);
                }

                if state_d.bar_visible.swap(next_vis, Ordering::SeqCst) != next_vis {
                    emit_visibility(&app_d, "bar", next_vis);
                }
            } else if let Some(bar_win) = app_d.get_webview_window("bar") {
                // Explorer restarted or taskbar temporarily hidden -> hide bar cleanly
                let _ = bar_win.hide();
                if let Some(hwnd) = bar_hwnd {
                    sync_bar_zorder_state(hwnd, false);
                }
                last_placement = None;
                if state_d.bar_visible.swap(false, Ordering::SeqCst) {
                    emit_visibility(&app_d, "bar", false);
                }
            }

            // Check Windows theme every ~3s
            if tick_count.is_multiple_of(10) {
                let mode = state_d
                    .config
                    .lock()
                    .map(|c| c.theme)
                    .unwrap_or(config::ThemeMode::Auto);
                let dark = resolve_is_dark_theme(mode);
                if state_d.last_theme_dark.swap(dark, Ordering::SeqCst) != dark {
                    if let Some(fh) = fly_hwnd {
                        apply_flyout_window_styles(fh, dark);
                    }
                    let _ = app_d.emit("theme-changed", dark);
                }
            }

            std::thread::sleep(Duration::from_millis(300));
        }
    });
}

/// Up to 1.2.5 the scheduled task started the whole program as administrator. When that happens
/// with this version, set up the separate reader once and continue with normal rights.
/// Returns true when a normal copy has taken over.
fn migrate_from_elevated_autostart(guard: &InstanceGuard) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    if !winutil::is_process_elevated() || !autostart::legacy_task_points_to(&exe) {
        return false;
    }
    // On any failure the old task stays, so nothing the user relies on disappears.
    if sensor_host::install(&exe).is_err() {
        return false;
    }
    guard.release();
    winutil::launch_as_desktop_user(&exe).is_ok()
}

fn startup_notice(energy: LoadHealth, config_damaged: bool) -> Option<String> {
    let text = match energy {
        LoadHealth::Restored => "Lịch sử điện bị hỏng, đã khôi phục từ bản sao lưu.",
        LoadHealth::Lost => "Lịch sử điện bị hỏng và không khôi phục được. File hỏng vẫn được giữ lại trong thư mục dữ liệu.",
        LoadHealth::Locked => "Windows đang khoá file lịch sử điện. Số liệu lần chạy này sẽ không được lưu, hãy mở lại PulseBar.",
        LoadHealth::Fine if config_damaged => "File cài đặt bị hỏng. Những mục còn đọc được đã được giữ lại.",
        LoadHealth::Fine => return None,
    };
    Some(text.to_string())
}

pub fn run() {
    let arg = std::env::args().nth(1);
    if let Some(code) = sensor_host::dispatch(arg.as_deref()) {
        std::process::exit(code);
    }

    let Some(mut instance_guard) = InstanceGuard::acquire() else {
        // Another PulseBar instance is already running in this session
        return;
    };
    if migrate_from_elevated_autostart(&instance_guard) {
        return;
    }
    if instance_guard.is_released() {
        let Some(again) = InstanceGuard::acquire() else { return };
        instance_guard = again;
    }

    tauri::Builder::default()
        .on_menu_event(|app, event| {
            tray::handle_menu_action(app, event.id().as_ref());
        })
        .setup(move |app| {
            let handle = app.handle().clone();
            // WebView2 refuses to share one folder between processes with different rights, and the
            // elevated version 1.2.5 may still be closing when this one starts.
            let local_data = app.path().app_local_data_dir()?;
            let webview_dir = local_data.join(if winutil::is_process_elevated() {
                "webview-admin"
            } else {
                "webview"
            });
            let config_path = default_config_path();
            let (mut cfg, config_damaged) = load_config(&config_path);
            if let Ok(exe) = std::env::current_exe() {
                autostart::repair_moved_entry(&exe);
                cfg.autostart = autostart::is_enabled(&exe);
                std::thread::spawn(move || {
                    std::thread::sleep(updater::HEALTHY_AFTER);
                    updater::discard_backup(&exe);
                    // Browser cache of older versions, never holds user data.
                    let _ = std::fs::remove_dir_all(local_data.join("EBWebView"));
                });
            }
            let is_dark = resolve_is_dark_theme(cfg.theme);

            let energy_path = config_path.with_file_name("energy.json");
            let (mut engine, energy_health) = SensorEngine::new(energy_path);
            let first_snap = engine.sample(&cfg);

            let state = Arc::new(AppState {
                config_path,
                config: Mutex::new(cfg),
                latest: Mutex::new(first_snap),
                engine: Mutex::new(engine),
                instance_guard,
                bar_user_hidden: AtomicBool::new(false),
                bar_visible: AtomicBool::new(true),
                flyout_visible: AtomicBool::new(false),
                last_flyout_hide_ms: AtomicU64::new(0),
                last_bar_rect: Mutex::new(None),
                last_theme_dark: AtomicBool::new(is_dark),
                handing_over: AtomicBool::new(false),
                last_update_check: Mutex::new(None),
                startup_notice: Mutex::new(startup_notice(energy_health, config_damaged)),
            });
            app.manage(Arc::clone(&state));

            // Create taskbar bar window
            let bar = WebviewWindowBuilder::new(app, "bar", WebviewUrl::App("index.html".into()))
                .title("PulseBar")
                .data_directory(webview_dir.clone())
                .inner_size(BAR_WIDTH_LOGICAL as f64, BAR_HEIGHT_LOGICAL as f64)
                .transparent(true)
                .decorations(false)
                .skip_taskbar(true)
                .shadow(false)
                .always_on_top(true)
                .resizable(false)
                .focused(false)
                .visible(false)
                .build()?;

            if let Ok(hwnd) = bar.hwnd() {
                apply_bar_window_styles(hwnd.0 as isize);
            }

            // Create flyout window (hidden until clicked)
            let flyout =
                WebviewWindowBuilder::new(app, "flyout", WebviewUrl::App("flyout.html".into()))
                    .title("PulseBar — Chi tiết")
                    .data_directory(webview_dir)
                    .inner_size(FLYOUT_WIDTH_LOGICAL as f64, FLYOUT_HEIGHT_LOGICAL as f64)
                    .transparent(true)
                    .decorations(false)
                    .skip_taskbar(true)
                    .shadow(true)
                    .always_on_top(true)
                    .resizable(false)
                    .visible(false)
                    .build()?;

            if let Ok(hwnd) = flyout.hwnd() {
                apply_flyout_window_styles(hwnd.0 as isize, is_dark);
            }

            let flyout_handle = handle.clone();
            flyout.on_window_event(move |event| {
                if let WindowEvent::Focused(false) = event {
                    hide_flyout_impl(&flyout_handle);
                }
            });

            tray::setup_tray(&handle)?;
            reanchor_bar_impl(&handle);
            spawn_taskbar_zorder_guard();
            spawn_background_loops(handle, state);

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_snapshot,
            get_config,
            update_config,
            get_theme_is_dark,
            toggle_flyout,
            hide_flyout,
            recheck_sensors,
            reset_energy_stats,
            check_update,
            apply_update,
            open_energy_folder,
            get_energy_history,
            get_recent_load,
            get_version,
            take_startup_notice,
            set_cpu_sensor,
            is_cpu_sensor_installed,
            show_bar_context_menu,
            open_pawnio_website,
            reanchor_bar,
            toggle_bar_visibility,
            exit_app
        ])
        .build(tauri::generate_context!())
        .expect("Lỗi khởi chạy PulseBar")
        .run(|_app, event| {
            // During an update both windows are gone while the new version is being watched.
            if let RunEvent::ExitRequested { code: None, api, .. } = event {
                api.prevent_exit();
            }
        });
}

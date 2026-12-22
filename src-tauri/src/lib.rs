pub mod autostart;
pub mod config;
pub mod sensors;
pub mod taskbar;
pub mod tray;
pub mod updater;

use crate::config::{default_config_path, load_config, sanitize, save_config, AppConfig};
use crate::sensors::cpu_temp_pawnio::PawnIoCpuTempProvider;
use crate::sensors::cpu_usage::{read_cpu_brand_name, CpuUsageProvider};
use crate::sensors::gpu_amd::AmdAdlGpuProvider;
use crate::sensors::gpu_nvml::{GpuProvider, NullGpuProvider, NvmlGpuProvider};
use crate::sensors::power::{
    build_history_lists, calc_evn_vnd, estimate_cpu_watts_fallback, load_energy_store,
    local_date_keys, psu_efficiency, roll_energy_store, save_energy_store, EnergyStore,
    PowerMetrics,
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
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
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
pub const FLYOUT_WIDTH_LOGICAL: i32 = 382;
pub const FLYOUT_HEIGHT_LOGICAL: i32 = 532;

#[derive(Debug, Clone, Serialize)]
struct VisibilityPayload {
    window: &'static str,
    visible: bool,
}

struct SensorEngine {
    cpu_name: String,
    cpu_usage: CpuUsageProvider,
    cpu_temp: PawnIoCpuTempProvider,
    gpu: Box<dyn GpuProvider>,
    energy_path: PathBuf,
    energy: EnergyStore,
    last_energy_ts: Instant,
    last_energy_save_ts: Instant,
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
    fn new(resource_dirs: Vec<PathBuf>, energy_path: PathBuf) -> Self {
        let gpu = create_gpu_provider();
        let (day_key, month_key, year_key) = local_date_keys();
        let energy = load_energy_store(&energy_path, &day_key, &month_key, &year_key);
        let now = Instant::now();
        Self {
            cpu_name: read_cpu_brand_name(),
            cpu_usage: CpuUsageProvider::new(),
            cpu_temp: PawnIoCpuTempProvider::new(resource_dirs),
            gpu,
            energy_path,
            energy,
            last_energy_ts: now,
            last_energy_save_ts: now,
        }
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
            let _ = save_energy_store(&self.energy_path, &self.energy);
            self.last_energy_save_ts = now;
        }

        let today_kwh = self.energy.today_wh / 1000.0;
        let month_kwh = self.energy.month_wh / 1000.0;
        let year_kwh = self.energy.year_wh / 1000.0;
        let (today_vnd, eff_rate, tariff_label) =
            calc_evn_vnd(today_kwh, cfg.evn_tariff, cfg.custom_vnd_per_kwh);
        let (month_vnd, _, _) = calc_evn_vnd(month_kwh, cfg.evn_tariff, cfg.custom_vnd_per_kwh);
        let (daily_history, monthly_history, yearly_history) =
            build_history_lists(&self.energy, cfg.evn_tariff, cfg.custom_vnd_per_kwh);
        let year_vnd = yearly_history
            .first()
            .map(|y| y.vnd)
            .unwrap_or_else(|| calc_evn_vnd(year_kwh, cfg.evn_tariff, cfg.custom_vnd_per_kwh).0);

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
            daily_history,
            monthly_history,
            yearly_history,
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
        let _ = save_energy_store(&self.energy_path, &self.energy);
        self.last_energy_save_ts = Instant::now();
    }

    fn reset_energy(&mut self) {
        let (day_key, month_key, year_key) = local_date_keys();
        self.energy = EnergyStore {
            day_key,
            month_key,
            year_key,
            today_wh: 0.0,
            month_wh: 0.0,
            year_wh: 0.0,
            daily_wh: std::collections::BTreeMap::new(),
            monthly_wh: std::collections::BTreeMap::new(),
            yearly_wh: std::collections::BTreeMap::new(),
        };
        self.flush_energy();
    }

    fn recheck(&mut self, cfg: &AppConfig) -> TelemetrySnapshot {
        self.cpu_temp.reinitialize();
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
            temp_status: if autostart::is_process_elevated() {
                TempStatus::MissingPawnio
            } else {
                TempStatus::NotElevated
            },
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
            daily_history: Vec::new(),
            monthly_history: Vec::new(),
            yearly_history: Vec::new(),
        },
    }
}

fn collect_resource_dirs(app: &AppHandle) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            dirs.push(parent.to_path_buf());
        }
    }
    if let Ok(res_dir) = app.path().resource_dir() {
        dirs.push(res_dir);
    }
    dirs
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

#[tauri::command]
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
        let actual = autostart::set_autostart(clean.autostart, &exe_path)?;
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

#[tauri::command]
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

#[tauri::command]
fn reset_energy_stats(app: AppHandle, state: tauri::State<'_, Arc<AppState>>) -> TelemetrySnapshot {
    let cfg = state.config.lock().map(|c| c.clone()).unwrap_or_default();
    let snap = state
        .engine
        .lock()
        .map(|mut e| {
            e.reset_energy();
            e.sample(&cfg)
        })
        .unwrap_or_else(|_| initial_placeholder_snapshot());
    if let Ok(mut latest) = state.latest.lock() {
        *latest = snap.clone();
    }
    let _ = app.emit("telemetry-update", &snap);
    snap
}

#[tauri::command]
fn restart_as_admin(app: AppHandle, state: tauri::State<'_, Arc<AppState>>) -> Result<(), String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("Không xác định được file thực thi: {e}"))?;
    // Release single-instance mutex before launching elevated child
    state.instance_guard.release();
    if let Err(err) = autostart::restart_as_admin(&exe) {
        return Err(err);
    }
    app.exit(0);
    Ok(())
}

#[tauri::command]
fn show_bar_context_menu(app: AppHandle) -> Result<(), String> {
    let menu = tray::build_context_menu(&app).map_err(|e| e.to_string())?;
    if let Some(bar) = app.get_webview_window("bar") {
        bar.popup_menu(&menu).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn check_update(state: tauri::State<'_, Arc<AppState>>) -> updater::UpdateStatus {
    let update_source = state
        .config
        .lock()
        .map(|c| c.update_dir.clone())
        .unwrap_or_else(|_| updater::default_update_dir());
    let current_exe = std::env::current_exe().unwrap_or_default();
    updater::check_for_update(&current_exe, env!("CARGO_PKG_VERSION"), &update_source)
}

#[tauri::command]
fn apply_update(app: AppHandle, state: tauri::State<'_, Arc<AppState>>) -> Result<(), String> {
    let update_source = state
        .config
        .lock()
        .map(|c| c.update_dir.clone())
        .unwrap_or_else(|_| updater::default_update_dir());
    let current_exe = std::env::current_exe()
        .map_err(|e| format!("Không xác định được file thực thi hiện tại: {e}"))?;
    let status = updater::check_for_update(&current_exe, env!("CARGO_PKG_VERSION"), &update_source);
    if !status.has_update {
        return Err(format!(
            "Bạn đang dùng phiên bản mới nhất (v{}).",
            status.current_version
        ));
    }

    let (source_exe, cleanup_source) =
        updater::prepare_update_binary(&update_source, status.latest_sha256.as_deref())?;

    // Save energy & release single-instance lock cleanly before self-replacing
    flush_energy_impl(&app);
    state.instance_guard.release();
    updater::launch_self_update(&source_exe, &current_exe, cleanup_source)?;
    app.exit(0);
    Ok(())
}

#[tauri::command]
fn open_energy_folder(state: tauri::State<'_, Arc<AppState>>) -> Result<(), String> {
    if let Some(dir) = state.config_path.parent() {
        autostart::open_url_in_browser(&dir.to_string_lossy())?;
    }
    Ok(())
}

#[tauri::command]
fn open_pawnio_website() -> Result<(), String> {
    autostart::open_url_in_browser("https://pawnio.eu")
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
        let cfg = state_t.config.lock().map(|c| c.clone()).unwrap_or_default();
        let interval_ms = cfg.refresh_ms.max(500);

        let any_visible = state_t.bar_visible.load(Ordering::SeqCst)
            || state_t.flyout_visible.load(Ordering::SeqCst);

        // Always sample so Wh/kWh electricity accumulation stays accurate even during fullscreen games
        if let Ok(mut eng) = state_t.engine.lock() {
            let snap = eng.sample(&cfg);
            if let Ok(mut latest) = state_t.latest.lock() {
                *latest = snap.clone();
            }
            if any_visible {
                let _ = app_t.emit("telemetry-update", &snap);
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
            if tick_count % 10 == 0 {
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

pub fn run() {
    let Some(instance_guard) = InstanceGuard::acquire() else {
        // Another PulseBar instance is already running in this session
        return;
    };

    tauri::Builder::default()
        .on_menu_event(|app, event| {
            tray::handle_menu_action(app, event.id().as_ref());
        })
        .setup(move |app| {
            let handle = app.handle().clone();
            let config_path = default_config_path();
            let mut cfg = load_config(&config_path);
            cfg.autostart = autostart::is_autostart_enabled();
            let is_dark = resolve_is_dark_theme(cfg.theme);

            let resource_dirs = collect_resource_dirs(&handle);
            let energy_path = config_path.with_file_name("energy.json");
            let mut engine = SensorEngine::new(resource_dirs, energy_path);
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
            });
            app.manage(Arc::clone(&state));

            // Create taskbar bar window
            let bar = WebviewWindowBuilder::new(app, "bar", WebviewUrl::App("index.html".into()))
                .title("PulseBar")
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
            restart_as_admin,
            show_bar_context_menu,
            open_pawnio_website,
            reanchor_bar,
            toggle_bar_visibility,
            exit_app
        ])
        .run(tauri::generate_context!())
        .expect("Lỗi khởi chạy PulseBar");
}

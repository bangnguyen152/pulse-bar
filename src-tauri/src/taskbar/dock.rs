use std::mem::size_of;
use windows::core::w;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GetWindowLongPtrW, GetWindowRect, IsWindowVisible,
    SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, HWND_TOPMOST, SWP_FRAMECHANGED, SWP_HIDEWINDOW,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

const DWMSBT_TRANSIENTWINDOW: i32 = 3; // Windows 11 Acrylic backdrop

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl PixelRect {
    pub fn width(&self) -> i32 {
        (self.right - self.left).max(0)
    }

    pub fn height(&self) -> i32 {
        (self.bottom - self.top).max(0)
    }
}

impl From<RECT> for PixelRect {
    fn from(r: RECT) -> Self {
        Self {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarPlacement {
    pub rect: PixelRect,
    pub visible: bool,
    pub dpi_scale: u32,
}

pub fn compute_bar_rect(
    taskbar: PixelRect,
    monitor: PixelRect,
    tray_left: i32,
    bar_width_logical: i32,
    bar_height_logical: i32,
    dpi_scale: f32,
    nudge_px: i32,
) -> BarPlacement {
    let scale = dpi_scale.clamp(1.0, 3.0);
    let dpi_pct = (scale * 100.0).round() as u32;

    // Auto-hide taskbar slid off bottom edge of primary monitor -> hide bar
    let taskbar_h = taskbar.height();
    if taskbar_h < 16 || taskbar.top >= monitor.bottom - 4 || taskbar.bottom <= monitor.top + 4 {
        return BarPlacement {
            rect: PixelRect {
                left: monitor.left,
                top: monitor.bottom,
                right: monitor.left,
                bottom: monitor.bottom,
            },
            visible: false,
            dpi_scale: dpi_pct,
        };
    }

    let w = ((bar_width_logical as f32) * scale).round() as i32;
    let max_h = (taskbar_h - (6.0 * scale).round() as i32).max(20);
    let h = (((bar_height_logical as f32) * scale).round() as i32).min(max_h);

    let gap = (6.0 * scale).round() as i32;
    let nudge = ((nudge_px as f32) * scale).round() as i32;
    let safe_margin = (8.0 * scale).round() as i32;

    // Never allow right edge to cross tray_left (protects ^ chevron & system tray icons)
    let desired_right = (tray_left - gap + nudge)
        .min(tray_left)
        .min(monitor.right - safe_margin);
    let left = desired_right - w;
    if left < monitor.left + safe_margin {
        return BarPlacement {
            rect: PixelRect {
                left: monitor.left + safe_margin,
                top: taskbar.top,
                right: monitor.left + safe_margin,
                bottom: taskbar.top,
            },
            visible: false,
            dpi_scale: dpi_pct,
        };
    }
    let right = desired_right;
    let top = taskbar.top + (taskbar_h - h) / 2;
    let bottom = top + h;

    BarPlacement {
        rect: PixelRect {
            left,
            top,
            right,
            bottom,
        },
        visible: true,
        dpi_scale: dpi_pct,
    }
}

pub fn compute_flyout_rect(
    bar_rect: PixelRect,
    work_area: PixelRect,
    flyout_w_px: i32,
    flyout_h_px: i32,
    gap_px: i32,
) -> PixelRect {
    let margin = 8;
    let max_w = (work_area.width() - margin * 2).max(240);
    let w = flyout_w_px.min(max_w);
    let max_h = (work_area.height() - gap_px - margin).max(160);
    let h = flyout_h_px.min(max_h);

    let right = bar_rect
        .right
        .min(work_area.right - margin)
        .max(work_area.left + w + margin);
    let left = (right - w).max(work_area.left + margin);
    let bottom = (work_area.bottom - gap_px).min(bar_rect.top - gap_px);
    let top = (bottom - h).max(work_area.top + margin);
    let clamped_bottom = (top + h).min(work_area.bottom - gap_px);
    PixelRect {
        left,
        top,
        right: left + w,
        bottom: clamped_bottom,
    }
}

pub fn apply_bar_window_styles(hwnd_raw: isize) {
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let next = (ex & !(WS_EX_APPWINDOW.0 as isize))
            | (WS_EX_TOOLWINDOW.0 as isize)
            | (WS_EX_NOACTIVATE.0 as isize)
            | (WS_EX_TOPMOST.0 as isize);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

pub fn apply_flyout_window_styles(hwnd_raw: isize, dark: bool) {
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let next = (ex & !(WS_EX_APPWINDOW.0 as isize)) | (WS_EX_TOOLWINDOW.0 as isize);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);

        let corner = DWMWCP_ROUND.0 as u32;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const _,
            size_of::<u32>() as u32,
        );

        let dark_val: i32 = if dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_val as *const _ as *const _,
            size_of::<i32>() as u32,
        );

        let backdrop = DWMSBT_TRANSIENTWINDOW;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &backdrop as *const _ as *const _,
            size_of::<i32>() as u32,
        );
    }
}

pub fn query_primary_monitor_and_work_area() -> Option<(PixelRect, PixelRect, f32)> {
    unsafe {
        let taskbar_hwnd = FindWindowW(w!("Shell_TrayWnd"), None).ok()?;
        let hmon = MonitorFromWindow(taskbar_hwnd, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hmon, &mut info).as_bool() {
            return None;
        }
        let dpi = GetDpiForWindow(taskbar_hwnd);
        let scale = if dpi >= 96 { dpi as f32 / 96.0 } else { 1.0 };
        Some((info.rcMonitor.into(), info.rcWork.into(), scale))
    }
}

pub fn compute_current_bar_placement(
    bar_width_logical: i32,
    bar_height_logical: i32,
    nudge_px: i32,
) -> Option<BarPlacement> {
    unsafe {
        let taskbar_hwnd = FindWindowW(w!("Shell_TrayWnd"), None).ok()?;
        if !IsWindowVisible(taskbar_hwnd).as_bool() {
            return None;
        }
        let mut tb_rect = RECT::default();
        GetWindowRect(taskbar_hwnd, &mut tb_rect).ok()?;
        let (monitor, _work, scale) = query_primary_monitor_and_work_area()?;

        let tray_hwnd = FindWindowExW(taskbar_hwnd, None, w!("TrayNotifyWnd"), None).ok()?;
        let mut tray_rect = RECT::default();
        GetWindowRect(tray_hwnd, &mut tray_rect).ok()?;
        // Guard against transient zero-rect during Explorer startup/restart
        if tray_rect.right <= tray_rect.left || tray_rect.bottom <= tray_rect.top {
            return None;
        }

        // Loop all direct visible Button siblings just left of TrayNotifyWnd (overflow chevron)
        let mut anchor_left = tray_rect.left;
        let mut prev_btn = HWND::default();
        while let Ok(btn_hwnd) = FindWindowExW(taskbar_hwnd, prev_btn, w!("Button"), None) {
            if btn_hwnd.0.is_null() {
                break;
            }
            if IsWindowVisible(btn_hwnd).as_bool() {
                let mut br = RECT::default();
                if GetWindowRect(btn_hwnd, &mut br).is_ok() {
                    let bw = br.right - br.left;
                    if bw > 8
                        && bw <= 64
                        && br.right <= tray_rect.left + 8
                        && br.left > tray_rect.left - 80
                    {
                        anchor_left = anchor_left.min(br.left);
                    }
                }
            }
            prev_btn = btn_hwnd;
        }

        Some(compute_bar_rect(
            tb_rect.into(),
            monitor,
            anchor_left,
            bar_width_logical,
            bar_height_logical,
            scale,
            nudge_px,
        ))
    }
}

pub fn position_bar_hwnd(hwnd_raw: isize, placement: BarPlacement, force_hide: bool) {
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe {
        if force_hide || !placement.visible {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_HIDEWINDOW,
            );
            return;
        }
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            placement.rect.left,
            placement.rect.top,
            placement.rect.width(),
            placement.rect.height(),
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

pub fn position_flyout_hwnd(hwnd_raw: isize, rect: PixelRect) {
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            rect.left,
            rect.top,
            rect.width(),
            rect.height(),
            SWP_SHOWWINDOW,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compute_bar_rect_clamps_and_respects_autohide() {
        let monitor = PixelRect { left: 0, top: 0, right: 1920, bottom: 1080 };
        let taskbar = PixelRect { left: 0, top: 1032, right: 1920, bottom: 1080 };
        let placed = compute_bar_rect(taskbar, monitor, 1740, 216, 40, 1.0, 0);
        assert!(placed.visible);
        assert_eq!(placed.rect.right, 1734);
        assert_eq!(placed.rect.left, 1518);
        assert_eq!(placed.rect.top, 1036);

        let hidden_tb = PixelRect { left: 0, top: 1078, right: 1920, bottom: 1126 };
        let auto_hidden = compute_bar_rect(hidden_tb, monitor, 1740, 216, 40, 1.0, 0);
        assert!(!auto_hidden.visible);

        // Review C2: tight tray_left must NOT overlap tray (hide if insufficient room)
        let tight = compute_bar_rect(taskbar, monitor, 100, 216, 40, 1.0, 0);
        assert!(!tight.visible, "bar should hide rather than overlap tray: {:?}", tight.rect);

        // Review C2: positive nudge_px must never cross tray_left
        let nudged = compute_bar_rect(taskbar, monitor, 1740, 216, 40, 1.0, 40);
        assert!(nudged.visible);
        assert!(nudged.rect.right <= 1740, "bar crossed tray_left: {:?}", nudged.rect);
    }

    #[test]
    fn test_compute_flyout_rect_stays_above_bar_in_work_area() {
        let bar = PixelRect { left: 1518, top: 1036, right: 1734, bottom: 1076 };
        let work = PixelRect { left: 0, top: 0, right: 1920, bottom: 1032 };
        let fly = compute_flyout_rect(bar, work, 356, 390, 10);
        assert_eq!(fly.bottom, 1022);
        assert_eq!(fly.right, 1734);
        assert_eq!(fly.left, 1378);
        assert!(fly.top >= work.top);

        // Review I3: short/high-DPI work area must clamp height so bottom never crosses work_area.bottom
        let short_work = PixelRect { left: 0, top: 0, right: 1366, bottom: 350 };
        let short_bar = PixelRect { left: 900, top: 354, right: 1116, bottom: 394 };
        let short_fly = compute_flyout_rect(short_bar, short_work, 356, 436, 10);
        assert!(short_fly.top >= short_work.top);
        assert!(short_fly.bottom <= short_work.bottom - 10, "flyout overflowed work_area: {:?}", short_fly);
    }
}

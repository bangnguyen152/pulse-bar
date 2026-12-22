use crate::taskbar::dock::{query_primary_monitor_and_work_area, PixelRect};
use windows::core::{w, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    MonitorFromWindow, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId,
    IsWindowVisible,
};

pub fn is_rect_fullscreen(wnd: PixelRect, monitor: PixelRect) -> bool {
    wnd.left <= monitor.left
        && wnd.top <= monitor.top
        && wnd.right >= monitor.right
        && wnd.bottom >= monitor.bottom
}

fn is_shell_class(class_name: &str) -> bool {
    matches!(
        class_name,
        "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "Progman"
            | "WorkerW"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
            | "XamlExplorerHostIslandWindow"
            | "XamlExplorerHostIslandWindow_WASDK"
            | "WinUIDesktopWin32WindowClass"
            | "Xaml_WindowedPopupClass"
            | "Shell_InputSwitchTopLevelWindow"
            | "Wnd_StartFeed"
            | "Windows.UI.Core.CoreWindow"
    )
}

fn is_shell_process_name(exe_name: &str) -> bool {
    matches!(
        exe_name.to_ascii_lowercase().as_str(),
        "explorer.exe"
            | "startmenuexperiencehost.exe"
            | "searchhost.exe"
            | "searchapp.exe"
            | "shellexperiencehost.exe"
            | "shellhost.exe"
            | "microsoftstartfeedprovider.exe"
            | "widgets.exe"
            | "textinputhost.exe"
    )
}

fn is_shell_process_path(full_path: &str) -> bool {
    let lower = full_path.to_ascii_lowercase();
    if lower.contains("\\windows\\systemapps\\")
        || lower.contains("\\windows\\immersivecontrolpanel\\")
    {
        return true;
    }
    let exe_name = lower.rsplit('\\').next().unwrap_or(lower.as_str());
    is_shell_process_name(exe_name)
}

unsafe fn query_window_process_path(hwnd: HWND) -> Option<String> {
    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 {
        return None;
    }
    let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let mut buf = [0u16; 260];
    let mut len = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(
        handle,
        PROCESS_NAME_WIN32,
        PWSTR(buf.as_mut_ptr()),
        &mut len,
    )
    .is_ok();
    let _ = CloseHandle(handle);
    if !ok || len == 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..len as usize]))
}

pub fn is_primary_fullscreen(own_hwnds: &[isize]) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() || !IsWindowVisible(fg).as_bool() {
            return false;
        }
        let fg_raw = fg.0 as isize;
        if own_hwnds.contains(&fg_raw) {
            return false;
        }

        let mut cls_buf = [0u16; 128];
        let len = GetClassNameW(fg, &mut cls_buf) as usize;
        if len > 0 {
            let cls = String::from_utf16_lossy(&cls_buf[..len]);
            if is_shell_class(&cls) {
                return false;
            }
        }

        if let Some(exe_path) = query_window_process_path(fg) {
            if is_shell_process_path(&exe_path) {
                return false;
            }
        }

        // Only hide primary taskbar bar when foreground window is on the primary monitor
        if let Ok(taskbar_hwnd) = FindWindowW(w!("Shell_TrayWnd"), None) {
            let primary_mon = MonitorFromWindow(taskbar_hwnd, MONITOR_DEFAULTTOPRIMARY);
            let fg_mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONULL);
            if !fg_mon.is_invalid() && fg_mon != primary_mon {
                return false;
            }
        }

        if let Ok(state) = SHQueryUserNotificationState() {
            if state == QUNS_RUNNING_D3D_FULL_SCREEN {
                return true;
            }
        }

        let mut rect = RECT::default();
        if GetWindowRect(fg, &mut rect).is_err() {
            return false;
        }

        if let Some((monitor, _work, _scale)) = query_primary_monitor_and_work_area() {
            return is_rect_fullscreen(rect.into(), monitor);
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_rect_fullscreen_detects_borderless_and_ignores_normal() {
        let monitor = PixelRect { left: 0, top: 0, right: 1920, bottom: 1080 };
        assert!(is_rect_fullscreen(monitor, monitor));
        let maximized = PixelRect { left: 0, top: 0, right: 1920, bottom: 1032 };
        assert!(!is_rect_fullscreen(maximized, monitor));
    }

    #[test]
    fn test_shell_start_and_search_processes_are_never_fullscreen() {
        assert!(is_shell_process_name("StartMenuExperienceHost.exe"));
        assert!(is_shell_process_name("SearchHost.exe"));
        assert!(is_shell_process_name("EXPLORER.EXE"));
        assert!(!is_shell_process_name("Valorant-Win64-Shipping.exe"));
        assert!(is_shell_class("XamlExplorerHostIslandWindow_WASDK"));
        assert!(is_shell_class("WinUIDesktopWin32WindowClass"));
        assert!(is_shell_process_path(r"C:\Windows\SystemApps\MicrosoftWindows.Client.CBS_cw5n1h2txyewy\SearchHost.exe"));
        assert!(!is_shell_process_path(r"C:\Program Files\Game\Game.exe"));
    }
}

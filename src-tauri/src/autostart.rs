use std::mem::size_of;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcessToken, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
    ShellExecuteExW, ShellExecuteW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL};

pub const TASK_NAME: &str = "PulseBar_Autostart";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn build_schtasks_args(enabled: bool, exe_path: &Path) -> Vec<String> {
    if enabled {
        let quoted = format!("\"{}\"", exe_path.display());
        vec![
            "/Create".to_string(),
            "/TN".to_string(),
            TASK_NAME.to_string(),
            "/TR".to_string(),
            quoted,
            "/SC".to_string(),
            "ONLOGON".to_string(),
            "/RL".to_string(),
            "HIGHEST".to_string(),
            "/F".to_string(),
        ]
    } else {
        vec![
            "/Delete".to_string(),
            "/TN".to_string(),
            TASK_NAME.to_string(),
            "/F".to_string(),
        ]
    }
}

pub fn is_process_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut ret_len: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elevation.TokenIsElevated != 0
    }
}

pub fn is_autostart_enabled() -> bool {
    Command::new("schtasks.exe")
        .args(["/Query", "/TN", TASK_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn format_runas_params(args: &[String]) -> String {
    args.iter()
        .map(|arg| {
            if arg.contains(' ') || arg.contains('"') || arg.contains('\t') {
                let escaped = arg.replace('"', "\\\"");
                format!("\"{escaped}\"")
            } else {
                arg.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn set_autostart(enabled: bool, exe_path: &Path) -> Result<bool, String> {
    let args = build_schtasks_args(enabled, exe_path);
    if is_process_elevated() {
        let output = Command::new("schtasks.exe")
            .args(&args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Không chạy được schtasks: {e}"))?;
        if output.status.success() || (!enabled && !is_autostart_enabled()) {
            return Ok(enabled);
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("Không cập nhật được tự khởi động: {}", stderr.trim()));
    }

    // Unelevated: run elevated schtasks.exe via ShellExecuteExW and wait for process exit
    let param_str = format_runas_params(&args);
    let params_w = to_wide(&param_str);
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: w!("schtasks.exe"),
        lpParameters: PCWSTR(params_w.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    let ok = unsafe { ShellExecuteExW(&mut sei) };
    if ok.is_err() {
        return Err("Bạn đã huỷ quyền quản trị (UAC), chưa cập nhật tự khởi động.".to_string());
    }
    if !sei.hProcess.is_invalid() {
        unsafe {
            let _ = WaitForSingleObject(sei.hProcess, 15_000);
            let _ = CloseHandle(sei.hProcess);
        }
    }
    Ok(is_autostart_enabled())
}

pub fn restart_as_admin(exe_path: &Path) -> Result<(), String> {
    let exe_w = to_wide(&exe_path.to_string_lossy());
    let res = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            PCWSTR(exe_w.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    if (res.0 as isize) <= 32 {
        Err("Không thể khởi động lại với quyền Admin (đã huỷ UAC).".to_string())
    } else {
        Ok(())
    }
}

pub fn open_url_in_browser(url: &str) -> Result<(), String> {
    let url_w = to_wide(url);
    let res = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(url_w.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    if (res.0 as isize) <= 32 {
        Err("Không mở được trình duyệt.".to_string())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_schtasks_args_enable_and_disable() {
        let exe = Path::new(r"C:\Tools\PulseBar\PulseBar.exe");
        let enable = build_schtasks_args(true, exe);
        assert_eq!(
            enable,
            vec![
                "/Create",
                "/TN",
                "PulseBar_Autostart",
                "/TR",
                "\"C:\\Tools\\PulseBar\\PulseBar.exe\"",
                "/SC",
                "ONLOGON",
                "/RL",
                "HIGHEST",
                "/F"
            ]
        );
        let disable = build_schtasks_args(false, exe);
        assert_eq!(disable, vec!["/Delete", "/TN", "PulseBar_Autostart", "/F"]);
    }

    #[test]
    fn test_format_runas_params_escapes_quoted_path_with_spaces() {
        let exe = Path::new(r"C:\My Tools\PulseBar\PulseBar.exe");
        let args = build_schtasks_args(true, exe);
        let joined = format_runas_params(&args);
        assert!(
            joined.contains(r#""\"C:\My Tools\PulseBar\PulseBar.exe\"""#),
            "expected escaped quoted path for CommandLineToArgvW, got: {joined}"
        );
    }
}

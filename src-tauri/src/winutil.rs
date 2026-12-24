//! Small Win32 helpers shared by autostart, the sensor host and the updater.

use std::mem::size_of;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Security::{
    DuplicateTokenEx, GetTokenInformation, SecurityImpersonation, TokenElevation, TokenPrimary,
    TOKEN_ACCESS_MASK, TOKEN_ADJUST_DEFAULT, TOKEN_ADJUST_SESSIONID, TOKEN_ASSIGN_PRIMARY,
    TOKEN_DUPLICATE, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Threading::{
    CreateProcessWithTokenW, GetCurrentProcess, GetExitCodeProcess, OpenProcess, OpenProcessToken,
    WaitForSingleObject, CREATE_PROCESS_LOGON_FLAGS, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, STARTUPINFOW,
};
use windows::Win32::UI::Shell::{
    FOLDERID_ProgramFiles, FOLDERID_System, SHGetKnownFolderPath, ShellExecuteExW, ShellExecuteW,
    KF_FLAG_DEFAULT, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetShellWindow, GetWindowThreadProcessId, SW_HIDE, SW_SHOWNORMAL,
};

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    unsafe {
        let raw = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let path = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0 as *const _));
        path.map(PathBuf::from)
    }
}

/// Asked from Windows rather than from an environment variable, which any program can change.
pub fn program_files_dir() -> PathBuf {
    known_folder(&FOLDERID_ProgramFiles).unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
}

pub fn system_dir() -> PathBuf {
    known_folder(&FOLDERID_System).unwrap_or_else(|| PathBuf::from(r"C:\Windows\System32"))
}

pub fn schtasks(args: &[&str]) -> std::io::Result<Output> {
    Command::new(system_dir().join("schtasks.exe"))
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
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
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elevation.TokenIsElevated != 0
    }
}

/// Runs `exe arg` through a UAC prompt and waits for it. `Ok(code)` is its exit code.
pub fn run_elevated_and_wait(exe: &Path, arg: &str, timeout_ms: u32) -> Result<u32, String> {
    let file = to_wide(&exe.to_string_lossy());
    let params = to_wide(arg);
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut sei)
            .map_err(|_| "Bạn chưa đồng ý ở hộp thoại quyền quản trị của Windows.".to_string())?;
        if sei.hProcess.is_invalid() {
            return Err("Windows không khởi chạy được bước cài đặt.".to_string());
        }
        let done = WaitForSingleObject(sei.hProcess, timeout_ms) == WAIT_OBJECT_0;
        let mut code = 0u32;
        let got = GetExitCodeProcess(sei.hProcess, &mut code).is_ok();
        let _ = CloseHandle(sei.hProcess);
        if done && got {
            Ok(code)
        } else {
            Err("Bước cài đặt mất quá nhiều thời gian, hãy thử lại.".to_string())
        }
    }
}

/// Starts `exe` with the normal (not elevated) rights of the signed-in desktop user.
/// Used once, when an elevated copy started by an old version hands over to the new layout.
pub fn launch_as_desktop_user(exe: &Path) -> Result<(), String> {
    unsafe {
        let shell = GetShellWindow();
        let mut pid = 0u32;
        GetWindowThreadProcessId(shell, Some(&mut pid));
        if pid == 0 {
            return Err("Không tìm thấy màn hình Windows.".to_string());
        }
        let fail = |e: windows::core::Error| format!("Không chạy lại được với quyền thường: {e}");
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map_err(fail)?;
        let mut token = HANDLE::default();
        let opened = OpenProcessToken(process, TOKEN_DUPLICATE, &mut token);
        let _ = CloseHandle(process);
        opened.map_err(fail)?;

        let access: TOKEN_ACCESS_MASK = TOKEN_QUERY
            | TOKEN_ASSIGN_PRIMARY
            | TOKEN_DUPLICATE
            | TOKEN_ADJUST_DEFAULT
            | TOKEN_ADJUST_SESSIONID;
        let mut primary = HANDLE::default();
        let duplicated =
            DuplicateTokenEx(token, access, None, SecurityImpersonation, TokenPrimary, &mut primary);
        let _ = CloseHandle(token);
        duplicated.map_err(fail)?;

        let app = to_wide(&exe.to_string_lossy());
        let mut cmd = to_wide(&format!("\"{}\"", exe.display()));
        let dir = to_wide(&exe.parent().unwrap_or(Path::new(".")).to_string_lossy());
        let si = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
        let mut pi = PROCESS_INFORMATION::default();
        let started = CreateProcessWithTokenW(
            primary,
            CREATE_PROCESS_LOGON_FLAGS(0),
            PCWSTR(app.as_ptr()),
            PWSTR(cmd.as_mut_ptr()),
            PROCESS_CREATION_FLAGS(0),
            None,
            PCWSTR(dir.as_ptr()),
            &si,
            &mut pi,
        );
        let _ = CloseHandle(primary);
        started.map_err(fail)?;
        let _ = CloseHandle(pi.hThread);
        let _ = CloseHandle(pi.hProcess);
        Ok(())
    }
}

pub fn open_with_shell(target: &str) -> Result<(), String> {
    let target = to_wide(target);
    let res = unsafe {
        ShellExecuteW(None, w!("open"), PCWSTR(target.as_ptr()), None, None, SW_SHOWNORMAL)
    };
    if (res.0 as isize) <= 32 {
        Err("Windows không mở được liên kết hoặc thư mục này.".to_string())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_folders_are_absolute_and_exist() {
        assert!(program_files_dir().is_absolute() && program_files_dir().is_dir());
        assert!(system_dir().join("schtasks.exe").is_file());
    }
}

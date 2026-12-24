//! Starts PulseBar with Windows, with normal rights, through the user's `Run` registry key.
//!
//! Versions up to 1.2.5 used a scheduled task that ran the program elevated from a folder any
//! program could write to. That task is only read here in order to replace it.

use crate::winutil::{run_elevated_and_wait, schtasks, system_dir, to_wide};
use std::path::Path;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY,
    RRF_RT_REG_SZ,
};

pub const LEGACY_TASK_NAME: &str = "PulseBar_Autostart";
pub const REMOVE_LEGACY_ARG: &str = "--remove-legacy-task";
const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const APPROVED_KEY: PCWSTR =
    w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
const VALUE_NAME: PCWSTR = w!("PulseBar");

fn run_command(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

fn read_run_value() -> Option<String> {
    let mut buf = vec![0u16; 2048];
    let mut len = (buf.len() * 2) as u32;
    let res = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            VALUE_NAME,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut len),
        )
    };
    if res != ERROR_SUCCESS {
        return None;
    }
    let chars = (len as usize / 2).min(buf.len());
    Some(String::from_utf16_lossy(&buf[..chars]).trim_end_matches('\0').to_string())
}

/// Task Manager's "Startup apps" page stores a disabled entry as an odd first byte.
fn disabled_in_task_manager() -> bool {
    let mut buf = [0u8; 32];
    let mut len = buf.len() as u32;
    let res = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            APPROVED_KEY,
            VALUE_NAME,
            RRF_RT_REG_BINARY,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut len),
        )
    };
    res == ERROR_SUCCESS && len > 0 && buf[0] & 1 == 1
}

pub fn enable(exe: &Path) -> Result<(), String> {
    let data = to_wide(&run_command(exe));
    let res = unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, APPROVED_KEY, VALUE_NAME);
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            VALUE_NAME,
            REG_SZ.0,
            Some(data.as_ptr() as *const _),
            (data.len() * 2) as u32,
        )
    };
    if res == ERROR_SUCCESS {
        Ok(())
    } else {
        Err("Windows không cho lưu mục tự khởi động.".to_string())
    }
}

fn disable() {
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE_NAME);
    }
}

pub fn is_enabled(exe: &Path) -> bool {
    let here = run_command(exe);
    (read_run_value().is_some_and(|v| v.eq_ignore_ascii_case(&here)) && !disabled_in_task_manager())
        || legacy_task_points_to(exe)
}

/// If the folder was moved, the old entry points at nothing: follow the program to its new place.
pub fn repair_moved_entry(exe: &Path) {
    if let Some(value) = read_run_value() {
        let old = value.trim_matches('"');
        if !old.is_empty() && !Path::new(old).exists() && !disabled_in_task_manager() {
            let _ = enable(exe);
        }
    }
}

/// Turning on never needs admin rights. Turning off does only while the old task still exists.
pub fn set_enabled(enabled: bool, exe: &Path) -> Result<bool, String> {
    if enabled {
        enable(exe)?;
        return Ok(true);
    }
    if legacy_task_points_to(exe) {
        if crate::winutil::is_process_elevated() {
            delete_legacy_task()?;
        } else {
            run_elevated_and_wait(exe, REMOVE_LEGACY_ARG, 30_000)?;
        }
    }
    disable();
    Ok(is_enabled(exe))
}

fn legacy_task_xml() -> Option<String> {
    // Elevated processes can read the definition itself, which keeps Vietnamese paths intact.
    if let Ok(bytes) = std::fs::read(system_dir().join("Tasks").join(LEGACY_TASK_NAME)) {
        if bytes.starts_with(&[0xFF, 0xFE]) {
            let units: Vec<u16> =
                bytes[2..].as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            return Some(String::from_utf16_lossy(&units));
        }
        return Some(String::from_utf8_lossy(&bytes).into_owned());
    }
    let out = schtasks(&["/Query", "/TN", LEGACY_TASK_NAME, "/XML"]).ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn xml_command(xml: &str) -> Option<String> {
    let start = xml.find("<Command>")? + "<Command>".len();
    let end = start + xml[start..].find("</Command>")?;
    Some(
        xml[start..end]
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&")
            .trim()
            .trim_matches('"')
            .to_string(),
    )
}

/// Only the task that starts *this* copy counts, never one that belongs to another folder.
pub fn legacy_task_points_to(exe: &Path) -> bool {
    // Console output may have lost accented letters, so compare the plain ones.
    fn plain(s: &str) -> String {
        s.chars().filter(|c| c.is_ascii() && *c != '?').collect::<String>().to_ascii_lowercase()
    }
    legacy_task_xml()
        .and_then(|xml| xml_command(&xml))
        .is_some_and(|cmd| plain(&cmd) == plain(&exe.to_string_lossy()))
}

pub fn delete_legacy_task() -> Result<(), String> {
    match schtasks(&["/Delete", "/TN", LEGACY_TASK_NAME, "/F"]) {
        Ok(out) if out.status.success() => Ok(()),
        _ => Err("Không gỡ được tác vụ tự khởi động cũ.".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_entry_is_quoted_so_spaces_cannot_be_hijacked() {
        assert_eq!(
            run_command(Path::new(r"C:\My Tools\PulseBar.exe")),
            "\"C:\\My Tools\\PulseBar.exe\""
        );
    }

    #[test]
    fn reads_the_command_of_an_old_task() {
        let xml = "<Exec><Command>\"C:\\A &amp; B\\PulseBar.exe\"</Command></Exec>";
        assert_eq!(xml_command(xml).as_deref(), Some(r"C:\A & B\PulseBar.exe"));
        assert_eq!(xml_command("<Exec/>"), None);
    }

    #[test]
    fn a_task_of_another_copy_is_not_ours() {
        assert!(!legacy_task_points_to(Path::new(r"C:\khong\ton\tai\PulseBar.exe")));
    }
}

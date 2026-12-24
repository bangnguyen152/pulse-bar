//! Updates from this project's own GitHub releases, over HTTPS, inside this process.
//!
//! No script and no program in %TEMP% takes part, so there is nothing to swap in between.
//! The new file is checked in memory, put in place, started and watched. If it does not
//! survive the first seconds the previous version comes back.

use crate::winutil::to_wide;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

const HOST: &str = "github.com";
const REPO_PATH: &str = "/bangnguyen152/pulse-bar/releases";
const MAX_MANIFEST: usize = 64 * 1024;
const MAX_EXE: usize = 64 * 1024 * 1024;
const WATCH: Duration = Duration::from_secs(12);
/// How long a new version must keep running before the old one is thrown away.
pub const HEALTHY_AFTER: Duration = Duration::from_secs(25);

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateManifest {
    pub version: String,
    pub sha256: String,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateState {
    UpToDate,
    Available,
    /// The question could not be answered. This is not the same as "up to date".
    Failed,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateStatus {
    pub state: UpdateState,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub notes: Option<String>,
    pub error: Option<String>,
}

/// Exactly `major.minor.patch`. Being strict also makes the value safe inside a URL.
pub fn parse_version(v: &str) -> Option<(u32, u32, u32)> {
    let parts: Vec<&str> = v.split('.').collect();
    let &[major, minor, patch] = parts.as_slice() else { return None };
    let number = |s: &str| {
        (!s.is_empty() && s.len() <= 6 && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse().ok())
            .flatten()
    };
    Some((number(major)?, number(minor)?, number(patch)?))
}

pub fn is_newer(current: &str, candidate: &str) -> bool {
    matches!((parse_version(current), parse_version(candidate)), (Some(c), Some(n)) if n > c)
}

pub fn parse_manifest(bytes: &[u8]) -> Result<UpdateManifest, String> {
    let manifest: UpdateManifest = serde_json::from_slice(bytes)
        .map_err(|_| "Thông tin bản cập nhật trên GitHub không đọc được.".to_string())?;
    let sha_ok = manifest.sha256.len() == 64 && manifest.sha256.bytes().all(|b| b.is_ascii_hexdigit());
    if parse_version(&manifest.version).is_none() || !sha_ok {
        return Err("Thông tin bản cập nhật trên GitHub không hợp lệ.".to_string());
    }
    Ok(manifest)
}

pub fn status_from(current: &str, manifest: &Result<UpdateManifest, String>) -> UpdateStatus {
    let base = UpdateStatus {
        state: UpdateState::Failed,
        current_version: current.to_string(),
        latest_version: None,
        notes: None,
        error: None,
    };
    match manifest {
        Err(e) => UpdateStatus { error: Some(e.clone()), ..base },
        Ok(m) => UpdateStatus {
            state: if is_newer(current, &m.version) {
                UpdateState::Available
            } else {
                UpdateState::UpToDate
            },
            latest_version: Some(m.version.clone()),
            notes: Some(m.notes.clone()).filter(|n| !n.is_empty()),
            ..base
        },
    }
}

pub fn fetch_manifest() -> Result<UpdateManifest, String> {
    let path = format!("{REPO_PATH}/latest/download/manifest.json");
    parse_manifest(&https_get(&path, MAX_MANIFEST, |_, _| {})?)
}

/// Downloads the file of exactly the announced version and checks it.
pub fn download(manifest: &UpdateManifest, progress: impl FnMut(u64, u64)) -> Result<Vec<u8>, String> {
    let path = format!("{REPO_PATH}/download/v{}/PulseBar.exe", manifest.version);
    let bytes = https_get(&path, MAX_EXE, progress)?;
    verify(&bytes, &manifest.sha256)?;
    Ok(bytes)
}

pub fn verify(bytes: &[u8], expected_sha256: &str) -> Result<(), String> {
    let actual: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    if !actual.eq_ignore_ascii_case(expected_sha256) {
        return Err("File tải về không khớp mã kiểm tra nên đã bị bỏ. Hãy thử lại sau.".to_string());
    }
    if !bytes.starts_with(b"MZ") {
        return Err("File tải về không phải chương trình Windows.".to_string());
    }
    Ok(())
}

fn sibling(exe: &Path, suffix: &str) -> PathBuf {
    let name = exe.file_name().unwrap_or_default().to_string_lossy();
    exe.with_file_name(format!("{name}.{suffix}"))
}

/// Windows allows renaming a running program, so the old one steps aside as `.bak`.
pub fn replace_exe(exe: &Path, new_bytes: &[u8]) -> Result<(), String> {
    let (new, bak) = (sibling(exe, "new"), sibling(exe, "bak"));
    fs::write(&new, new_bytes).map_err(|_| {
        let _ = fs::remove_file(&new);
        "Không ghi được vào thư mục chứa PulseBar. Hãy chuyển PulseBar sang thư mục khác, \
         ví dụ trong Documents, rồi thử lại."
            .to_string()
    })?;
    let _ = fs::remove_file(&bak);
    let swap = fs::rename(exe, &bak).and_then(|_| {
        fs::rename(&new, exe).inspect_err(|_| {
            let _ = fs::rename(&bak, exe);
        })
    });
    swap.map_err(|e| {
        let _ = fs::remove_file(&new);
        format!("Không thay được file chương trình, bản cũ vẫn giữ nguyên: {e}")
    })
}

/// Puts the previous version back. The one that failed is kept as `.bad`.
pub fn restore_backup(exe: &Path) -> std::io::Result<()> {
    let (bak, bad) = (sibling(exe, "bak"), sibling(exe, "bad"));
    if !bak.exists() {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    let _ = fs::remove_file(&bad);
    fs::rename(exe, &bad)?;
    fs::rename(&bak, exe)
}

/// Called once this version has proven that it runs.
pub fn discard_backup(exe: &Path) {
    for suffix in ["bak", "bad", "new"] {
        let _ = fs::remove_file(sibling(exe, suffix));
    }
}

fn spawn(exe: &Path) -> std::io::Result<Child> {
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    Command::new(exe).arg("--updated").creation_flags(CREATE_NEW_PROCESS_GROUP).spawn()
}

/// Starts the new version and stays around for a few seconds without any window.
/// Returns false when the previous version had to be brought back.
pub fn launch_and_watch(exe: &Path) -> bool {
    let healthy = match spawn(exe) {
        Err(_) => false,
        Ok(mut child) => {
            let deadline = Instant::now() + WATCH;
            loop {
                match child.try_wait() {
                    Ok(Some(status)) => break status.success(),
                    Ok(None) if Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(200));
                    }
                    _ => break true,
                }
            }
        }
    };
    if !healthy && restore_backup(exe).is_ok() {
        let _ = spawn(exe);
    }
    healthy
}

struct Handle(*mut core::ffi::c_void);

impl Handle {
    fn new(raw: *mut core::ffi::c_void) -> Result<Self, String> {
        if raw.is_null() {
            Err(OFFLINE.to_string())
        } else {
            Ok(Self(raw))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

const OFFLINE: &str = "Không kết nối được GitHub. Kiểm tra mạng rồi thử lại.";

/// GET from github.com only. Redirects to GitHub's file servers stay on HTTPS: WinHTTP refuses
/// to follow one down to plain HTTP, and certificates are always checked.
fn https_get(path: &str, limit: usize, mut progress: impl FnMut(u64, u64)) -> Result<Vec<u8>, String> {
    let offline = |_| OFFLINE.to_string();
    let (agent, host, verb, path) = (to_wide("PulseBar"), to_wide(HOST), to_wide("GET"), to_wide(path));
    unsafe {
        let session = Handle::new(WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        let _ = WinHttpSetTimeouts(session.0, 8_000, 8_000, 15_000, 20_000);
        let connection = Handle::new(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), 443, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            PCWSTR(verb.as_ptr()),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(offline)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(offline)?;

        let number = |what: u32| -> Option<u32> {
            let (mut value, mut len) = (0u32, 4u32);
            WinHttpQueryHeaders(
                request.0,
                what | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut value as *mut u32 as *mut _),
                &mut len,
                std::ptr::null_mut(),
            )
            .ok()
            .map(|_| value)
        };
        match number(WINHTTP_QUERY_STATUS_CODE) {
            Some(200) => {}
            Some(code) => return Err(format!("GitHub trả lời lỗi {code}. Hãy thử lại sau.")),
            None => return Err(OFFLINE.to_string()),
        }
        let total = number(WINHTTP_QUERY_CONTENT_LENGTH).unwrap_or(0) as u64;

        let mut out = Vec::new();
        loop {
            let mut available = 0u32;
            WinHttpQueryDataAvailable(request.0, &mut available).map_err(offline)?;
            if available == 0 {
                break;
            }
            if out.len() + available as usize > limit {
                return Err("File tải về lớn bất thường nên đã bị bỏ.".to_string());
            }
            let start = out.len();
            out.resize(start + available as usize, 0);
            let mut read = 0u32;
            WinHttpReadData(request.0, out[start..].as_mut_ptr() as *mut _, available, &mut read)
                .map_err(offline)?;
            out.truncate(start + read as usize);
            if read == 0 {
                break;
            }
            progress(out.len() as u64, total);
        }
        if total > 0 && out.len() as u64 != total {
            return Err("Mạng bị ngắt giữa chừng. Hãy thử lại.".to_string());
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn manifest(version: &str) -> Result<UpdateManifest, String> {
        parse_manifest(format!(r#"{{"version":"{version}","sha256":"{SHA}"}}"#).as_bytes())
    }

    #[test]
    fn only_a_higher_version_is_an_update() {
        assert!(is_newer("1.2.5", "1.3.0"));
        assert!(is_newer("1.9.0", "1.10.0"));
        assert!(!is_newer("1.3.0", "1.3.0"));
        assert!(!is_newer("1.3.0", "1.0.0"));
        assert!(!is_newer("1.3.0", "rác"));
    }

    #[test]
    fn being_offline_is_not_up_to_date() {
        let st = status_from("1.3.0", &Err(OFFLINE.to_string()));
        assert_eq!(st.state, UpdateState::Failed);
        assert!(st.error.is_some());
        assert_eq!(status_from("1.3.0", &manifest("1.0.0")).state, UpdateState::UpToDate);
        assert_eq!(status_from("1.3.0", &manifest("1.4.0")).state, UpdateState::Available);
    }

    #[test]
    fn a_strange_manifest_is_refused() {
        for v in ["1.4", "1.4.0/../../x", "v1.4.0", "1.4.0-beta", "1..0", "", "1.4.+0"] {
            assert!(manifest(v).is_err(), "{v}");
        }
        assert!(parse_manifest(br#"{"version":"1.4.0","sha256":""}"#).is_err());
        assert!(parse_manifest(b"<html>").is_err());
    }

    #[test]
    fn the_checksum_must_match_and_be_a_program() {
        assert!(verify(b"abc", SHA).unwrap_err().contains("không phải"));
        assert!(verify(b"abd", SHA).unwrap_err().contains("không khớp"));
    }

    #[test]
    fn replace_then_restore_brings_the_old_version_back() {
        let dir = crate::storage::test_dir("replace");
        let exe = dir.join("PulseBar.exe");
        fs::write(&exe, "old").unwrap();
        replace_exe(&exe, b"new").unwrap();
        assert_eq!(fs::read_to_string(&exe).unwrap(), "new");
        restore_backup(&exe).unwrap();
        assert_eq!(fs::read_to_string(&exe).unwrap(), "old");
        assert_eq!(fs::read_to_string(sibling(&exe, "bad")).unwrap(), "new");
        discard_backup(&exe);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_version_that_cannot_start_is_rolled_back() {
        let dir = crate::storage::test_dir("rollback");
        let exe = dir.join("PulseBar.exe");
        // `where.exe` exits with an error for "--updated"; good enough as a program that fails.
        let failing = fs::read(crate::winutil::system_dir().join("where.exe")).unwrap();
        fs::write(&exe, &failing).unwrap();
        replace_exe(&exe, b"MZ not really a program").unwrap();
        assert!(!launch_and_watch(&exe));
        assert_eq!(fs::read(&exe).unwrap(), failing);
        std::thread::sleep(Duration::from_millis(300));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    #[ignore = "uses the network"]
    fn live_manifest_is_readable() {
        assert!(parse_version(&fetch_manifest().unwrap().version).is_some());
        assert!(https_get("/bangnguyen152/pulse-bar/releases/download/v0.0.0/x", 10, |_, _| {}).is_err());
    }
}

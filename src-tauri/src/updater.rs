use serde::{Deserialize, Serialize};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateManifest {
    pub version: String,
    pub built_at: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateStatus {
    pub current_version: String,
    pub current_sha256: String,
    pub latest_version: Option<String>,
    pub latest_built_at: Option<String>,
    pub latest_sha256: Option<String>,
    pub notes: Option<String>,
    pub has_update: bool,
    pub source_dir: String,
}

/// Self-contained FIPS 180-4 SHA-256 (zero external crates, 100% offline).
pub fn sha256_bytes(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(((data.len() + 9 + 63) / 64) * 64);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for word in h {
        out.push_str(&format!("{word:08x}"));
    }
    out
}

pub fn compute_file_sha256(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    Some(sha256_bytes(&bytes))
}

pub const DEFAULT_GITHUB_RELEASE_URL: &str =
    "https://github.com/bangnguyen152/pulse-bar/releases/latest/download";

pub fn default_update_dir() -> String {
    DEFAULT_GITHUB_RELEASE_URL.to_string()
}

pub fn resolve_update_exe(update_dir: &Path) -> Option<PathBuf> {
    let candidate = update_dir.join("PulseBar.exe");
    if candidate.is_file() {
        return Some(candidate);
    }
    None
}

pub fn is_http_url(source: &str) -> bool {
    let s = source.trim().to_ascii_lowercase();
    s.starts_with("https://") || s.starts_with("http://")
}

pub fn build_remote_urls(base_url: &str) -> (String, String) {
    let trimmed = base_url.trim().trim_end_matches('/');
    (
        format!("{trimmed}/manifest.json"),
        format!("{trimmed}/PulseBar.exe"),
    )
}

fn fetch_remote_text(url: &str) -> Option<String> {
    let q = ps_single_quote(url);
    let cmd = format!(
        "[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; \
         $r = Invoke-WebRequest -Uri {q} -UseBasicParsing -TimeoutSec 12 -Headers @{{'User-Agent'='PulseBar-Updater'}}; \
         [Console]::OutputEncoding = [System.Text.Encoding]::UTF8; \
         if ($r.Content -is [byte[]]) {{ [Console]::Out.Write([System.Text.Encoding]::UTF8.GetString($r.Content)) }} else {{ [Console]::Out.Write($r.Content) }}"
    );
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &cmd])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        None
    }
}

pub fn download_remote_exe(url: &str, dest: &Path) -> Result<(), String> {
    let q_url = ps_single_quote(url);
    let q_dst = ps_single_quote(&dest.to_string_lossy());
    let cmd = format!(
        "$ErrorActionPreference = 'Stop'; \
         [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; \
         Invoke-WebRequest -Uri {q_url} -OutFile {q_dst} -UseBasicParsing -TimeoutSec 120 -Headers @{{'User-Agent'='PulseBar-Updater'}}"
    );
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &cmd])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Không chạy được tiến trình tải cập nhật: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("Tải bản cập nhật thất bại: {}", err.trim()));
    }
    Ok(())
}

pub fn check_for_update(
    current_exe: &Path,
    current_version: &str,
    update_source: &str,
) -> UpdateStatus {
    let current_sha = compute_file_sha256(current_exe).unwrap_or_default();

    if is_http_url(update_source) {
        let (manifest_url, _exe_url) = build_remote_urls(update_source);
        let manifest = fetch_remote_text(&manifest_url)
            .and_then(|s| serde_json::from_str::<UpdateManifest>(s.trim_start_matches('\u{feff}')).ok());
        let remote_sha = manifest
            .as_ref()
            .map(|m| m.sha256.trim().to_ascii_lowercase())
            .unwrap_or_default();
        let has_update = manifest.is_some()
            && !remote_sha.is_empty()
            && !current_sha.is_empty()
            && remote_sha != current_sha;

        return UpdateStatus {
            current_version: current_version.to_string(),
            current_sha256: current_sha,
            latest_version: manifest.as_ref().map(|m| m.version.clone()),
            latest_built_at: manifest.as_ref().map(|m| m.built_at.clone()),
            latest_sha256: (!remote_sha.is_empty()).then_some(remote_sha),
            notes: manifest.as_ref().map(|m| m.notes.clone()),
            has_update,
            source_dir: update_source.trim().to_string(),
        };
    }

    let update_dir = Path::new(update_source.trim());
    let manifest = std::fs::read_to_string(update_dir.join("manifest.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<UpdateManifest>(s.trim_start_matches('\u{feff}')).ok());

    let source_exe = resolve_update_exe(update_dir);
    let source_sha = source_exe
        .as_deref()
        .and_then(compute_file_sha256)
        .unwrap_or_default();

    let same_file = source_exe
        .as_deref()
        .and_then(|s| std::fs::canonicalize(s).ok())
        .zip(std::fs::canonicalize(current_exe).ok())
        .map(|(a, b)| a == b)
        .unwrap_or(false);

    let has_update = !same_file
        && !source_sha.is_empty()
        && !current_sha.is_empty()
        && source_sha != current_sha;

    UpdateStatus {
        current_version: current_version.to_string(),
        current_sha256: current_sha,
        latest_version: manifest.as_ref().map(|m| m.version.clone()),
        latest_built_at: manifest.as_ref().map(|m| m.built_at.clone()),
        latest_sha256: (!source_sha.is_empty()).then_some(source_sha),
        notes: manifest.as_ref().map(|m| m.notes.clone()),
        has_update,
        source_dir: update_dir.to_string_lossy().to_string(),
    }
}

pub fn prepare_update_binary(
    update_source: &str,
    expected_sha256: Option<&str>,
) -> Result<(PathBuf, bool), String> {
    if is_http_url(update_source) {
        let (_manifest_url, exe_url) = build_remote_urls(update_source);
        let temp_exe = std::env::temp_dir().join(format!("pulsebar_dl_{}.exe", std::process::id()));
        download_remote_exe(&exe_url, &temp_exe)?;
        if let Some(exp) = expected_sha256.filter(|s| !s.trim().is_empty()) {
            let actual = compute_file_sha256(&temp_exe).unwrap_or_default();
            if actual != exp.trim().to_ascii_lowercase() {
                let _ = std::fs::remove_file(&temp_exe);
                return Err(
                    "File tải về không khớp mã SHA-256 (có thể lỗi mạng), đã huỷ cập nhật."
                        .to_string(),
                );
            }
        }
        return Ok((temp_exe, true));
    }

    let update_dir = Path::new(update_source.trim());
    let Some(source_exe) = resolve_update_exe(update_dir) else {
        return Err("Không tìm thấy file PulseBar.exe bản mới trong thư mục cập nhật.".to_string());
    };
    Ok((source_exe, false))
}

fn ps_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

pub fn build_self_update_script(
    pid: u32,
    source_exe: &Path,
    target_exe: &Path,
    cleanup_source: bool,
) -> String {
    let src = ps_single_quote(&source_exe.to_string_lossy());
    let dst = ps_single_quote(&target_exe.to_string_lossy());
    let work_dir = target_exe
        .parent()
        .map(|p| ps_single_quote(&p.to_string_lossy()))
        .unwrap_or_else(|| "'.'".to_string());
    let cleanup_line = if cleanup_source {
        format!(
            "if ($copied) {{ Remove-Item -LiteralPath {src} -Force -ErrorAction SilentlyContinue }}\n"
        )
    } else {
        String::new()
    };

    format!(
        r#"$ErrorActionPreference = 'SilentlyContinue'
$oldPid = {pid}
for ($i = 0; $i -lt 50; $i++) {{
    if (-not (Get-Process -Id $oldPid -ErrorAction SilentlyContinue)) {{ break }}
    Start-Sleep -Milliseconds 150
}}
$copied = $false
for ($j = 0; $j -lt 30; $j++) {{
    try {{
        Copy-Item -LiteralPath {src} -Destination {dst} -Force -ErrorAction Stop
        $copied = $true
        break
    }} catch {{
        Start-Sleep -Milliseconds 250
    }}
}}
{cleanup_line}Start-Process -FilePath {dst} -WorkingDirectory {work_dir}
Start-Sleep -Milliseconds 150
Remove-Item -LiteralPath $MyInvocation.MyCommand.Path -Force -ErrorAction SilentlyContinue
"#
    )
}

fn spawn_detached_ps1(script_path: &Path) -> Result<(), String> {
    // Note: CREATE_NO_WINDOW and DETACHED_PROCESS are mutually exclusive on Windows;
    // combining them causes powershell.exe to exit 0 without running -File.
    Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-File",
            &script_path.to_string_lossy(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
        .spawn()
        .map_err(|e| format!("Không khởi chạy được tiến trình cập nhật: {e}"))?;
    Ok(())
}

pub fn launch_self_update(
    source_exe: &Path,
    target_exe: &Path,
    cleanup_source: bool,
) -> Result<(), String> {
    if !source_exe.is_file() {
        return Err("Không tìm thấy file PulseBar.exe bản mới trong thư mục cập nhật.".to_string());
    }
    let pid = std::process::id();
    let script = build_self_update_script(pid, source_exe, target_exe, cleanup_source);
    let script_path = std::env::temp_dir().join(format!("pulsebar_self_update_{pid}.ps1"));
    // Prepend UTF-8 BOM so Windows PowerShell 5.1 parses Unicode/Vietnamese paths reliably.
    let mut bytes = Vec::with_capacity(3 + script.len());
    bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    bytes.extend_from_slice(script.as_bytes());
    std::fs::write(&script_path, bytes)
        .map_err(|e| format!("Không tạo được script cập nhật tạm: {e}"))?;

    spawn_detached_ps1(&script_path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn test_sha256_known_vector() {
        assert_eq!(
            sha256_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn test_check_for_update_detects_changed_and_same_binary() {
        let base = std::env::temp_dir().join("pulsebar_updater_test");
        let _ = fs::remove_dir_all(&base);
        let run_dir = base.join("run");
        let upd_dir = base.join("updates");
        fs::create_dir_all(&run_dir).unwrap();
        fs::create_dir_all(&upd_dir).unwrap();

        let cur = run_dir.join("PulseBar.exe");
        let nxt = upd_dir.join("PulseBar.exe");
        fs::write(&cur, b"old-binary-v1").unwrap();
        fs::write(&nxt, b"old-binary-v1").unwrap();
        let upd_str = upd_dir.to_string_lossy().to_string();
        let st_same = check_for_update(&cur, "1.0.0", &upd_str);
        assert!(!st_same.has_update);

        fs::write(&nxt, b"new-binary-v1.1").unwrap();
        fs::write(
            upd_dir.join("manifest.json"),
            r#"{"version":"1.1.0","built_at":"2026-12-20 19:30","notes":"Bản mới"}"#,
        )
        .unwrap();
        let st_new = check_for_update(&cur, "1.0.0", &upd_str);
        assert!(st_new.has_update);
        assert_eq!(st_new.latest_version.as_deref(), Some("1.1.0"));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_build_self_update_script_handles_paths_with_spaces_and_quotes() {
        let src = Path::new(r"C:\My Updates\PulseBar.exe");
        let dst = Path::new(r"C:\Users\O'Neil\PulseBar\PulseBar.exe");
        let script = build_self_update_script(4321, src, dst, true);
        assert!(script.contains("$oldPid = 4321"));
        assert!(script.contains("'C:\\My Updates\\PulseBar.exe'"));
        assert!(script.contains("'C:\\Users\\O''Neil\\PulseBar\\PulseBar.exe'"));
        assert!(script.contains("Remove-Item -LiteralPath 'C:\\My Updates\\PulseBar.exe'"));
    }

    #[test]
    fn test_remote_url_detection_and_formatting() {
        assert!(is_http_url("https://github.com/user/pulse-bar/releases/latest/download/"));
        assert!(!is_http_url(r"C:\Tools\PulseBar\updates"));
        let (m, e) = build_remote_urls("https://github.com/user/pulse-bar/releases/latest/download/");
        assert_eq!(m, "https://github.com/user/pulse-bar/releases/latest/download/manifest.json");
        assert_eq!(e, "https://github.com/user/pulse-bar/releases/latest/download/PulseBar.exe");
    }

    #[test]
    fn test_detached_powershell_actually_executes_script() {
        let base = std::env::temp_dir().join(format!("pulsebar_ps_exec_{}", std::process::id()));
        let _ = fs::create_dir_all(&base);
        let marker = base.join("ran.txt");
        let ps1 = base.join("test.ps1");
        let _ = fs::remove_file(&marker);
        let q_marker = ps_single_quote(&marker.to_string_lossy());
        let body = format!("Set-Content -LiteralPath {q_marker} -Value 'OK'\n");
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(body.as_bytes());
        fs::write(&ps1, bytes).unwrap();

        spawn_detached_ps1(&ps1).unwrap();

        let mut ran = false;
        for _ in 0..40 {
            if marker.is_file() {
                ran = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let _ = fs::remove_dir_all(&base);
        assert!(ran, "Detached PowerShell self-update script must execute");
    }
}

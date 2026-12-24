//! Writing settings and history so that a crash or power cut cannot lose them.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Không tạo được thư mục dữ liệu: {e}"))?;
    }
    let tmp = path.with_extension("json.tmp");
    let write = || -> std::io::Result<()> {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        // Without this the rename can reach the disk before the content after a power cut.
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    };
    write().map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Không lưu được {}: {e}", path.file_name().unwrap_or_default().to_string_lossy())
    })
}

fn stamped(path: &Path, tag: &str) -> PathBuf {
    let ts = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let mut candidate = path.with_file_name(format!("{stem}.{tag}-{ts}.json"));
    let mut n = 1;
    while candidate.exists() {
        candidate = path.with_file_name(format!("{stem}.{tag}-{ts}-{n}.json"));
        n += 1;
    }
    candidate
}

/// Moves a damaged file aside instead of overwriting it.
pub fn quarantine(path: &Path) -> bool {
    fs::rename(path, stamped(path, "hong")).is_ok()
}

pub fn keep_copy(path: &Path, tag: &str) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    fs::copy(path, stamped(path, tag))
        .map(|_| ())
        .map_err(|e| format!("Không tạo được bản sao lưu: {e}"))
}

pub enum ReadOutcome {
    Missing,
    /// The file exists but Windows would not let us read it, so nothing is known about it.
    Unreadable,
    Bytes(Vec<u8>),
}

/// Antivirus and backup tools hold files for a moment, so a failed read is tried again.
pub fn read_patiently(path: &Path) -> ReadOutcome {
    for attempt in 0..5 {
        match fs::read(path) {
            Ok(b) => return ReadOutcome::Bytes(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return ReadOutcome::Missing,
            Err(_) if attempt < 4 => std::thread::sleep(Duration::from_millis(150)),
            Err(_) => {}
        }
    }
    ReadOutcome::Unreadable
}

#[cfg(test)]
pub fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pulsebar_test_{}_{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_replaces_and_leaves_no_temp_file() {
        let dir = test_dir("atomic");
        let p = dir.join("a.json");
        write_atomic(&p, b"1").unwrap();
        write_atomic(&p, b"2").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"2");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn quarantine_never_overwrites_an_earlier_one() {
        let dir = test_dir("quarantine");
        let p = dir.join("a.json");
        for _ in 0..3 {
            fs::write(&p, b"bad").unwrap();
            assert!(quarantine(&p));
        }
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
        let _ = fs::remove_dir_all(dir);
    }
}

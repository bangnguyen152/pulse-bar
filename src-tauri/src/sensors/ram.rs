use crate::sensors::RamMetrics;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

pub fn ram_from_bytes(total: u64, avail: u64, load_pct: u32) -> RamMetrics {
    let used = total.saturating_sub(avail);
    RamMetrics {
        usage_pct: (load_pct as f32).clamp(0.0, 100.0),
        used_gb: (used as f64 / GIB) as f32,
        total_gb: (total as f64 / GIB) as f32,
        available_gb: (avail as f64 / GIB) as f32,
    }
}

pub fn read_ram_metrics() -> RamMetrics {
    let mut mem = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut mem) }.is_ok() {
        ram_from_bytes(mem.ullTotalPhys, mem.ullAvailPhys, mem.dwMemoryLoad)
    } else {
        RamMetrics {
            usage_pct: 0.0,
            used_gb: 0.0,
            total_gb: 0.0,
            available_gb: 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ram_from_bytes_calculates_gb() {
        let gib = 1024u64 * 1024 * 1024;
        let total = 16 * gib;
        let avail = (9.3 * gib as f64) as u64;
        let m = ram_from_bytes(total, avail, 42);
        assert!((m.total_gb - 16.0).abs() < 0.05);
        assert!((m.available_gb - 9.3).abs() < 0.05);
        assert!((m.used_gb - 6.7).abs() < 0.05);
        assert_eq!(m.usage_pct, 42.0);
    }
}

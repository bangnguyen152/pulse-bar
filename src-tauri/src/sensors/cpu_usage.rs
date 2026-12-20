use windows::core::PCWSTR;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
use windows::Win32::System::Threading::GetSystemTimes;

#[derive(Debug, Clone, Copy, Default)]
pub struct CpuTimes {
    pub idle: u64,
    pub kernel: u64,
    pub user: u64,
}

fn filetime_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

pub fn compute_cpu_usage(prev: CpuTimes, curr: CpuTimes) -> f32 {
    let idle_delta = curr.idle.saturating_sub(prev.idle);
    let kernel_delta = curr.kernel.saturating_sub(prev.kernel);
    let user_delta = curr.user.saturating_sub(prev.user);
    // On Windows, kernel time includes idle time.
    let total = kernel_delta.saturating_add(user_delta);
    if total == 0 {
        return 0.0;
    }
    let busy = total.saturating_sub(idle_delta);
    ((busy as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
}

pub fn shorten_cpu_name(raw: &str) -> String {
    let cleaned = raw
        .replace("(R)", "")
        .replace("(TM)", "")
        .replace("Intel Core", "")
        .replace("AMD", "")
        .replace("CPU", "");
    let trimmed = cleaned.split('@').next().unwrap_or(&cleaned);
    let trimmed = trimmed
        .split("Processor")
        .next()
        .unwrap_or(trimmed)
        .trim();
    // Strip trailing "N-Core" suffix like "8-Core"
    let parts: Vec<&str> = trimmed.split_whitespace().collect();
    let filtered: Vec<&str> = parts
        .into_iter()
        .filter(|p| !p.ends_with("-Core"))
        .collect();
    let out = filtered.join(" ");
    if out.is_empty() {
        "CPU".to_string()
    } else {
        out
    }
}

pub fn read_cpu_brand_name() -> String {
    let subkey: Vec<u16> = "HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0\0"
        .encode_utf16()
        .collect();
    let val_name: Vec<u16> = "ProcessorNameString\0".encode_utf16().collect();
    let mut buf = vec![0u16; 256];
    let mut byte_len = (buf.len() * 2) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(val_name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut byte_len),
        )
    };
    if status.is_ok() {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let raw = String::from_utf16_lossy(&buf[..len]);
        return shorten_cpu_name(&raw);
    }
    "CPU".to_string()
}

pub struct CpuUsageProvider {
    prev: Option<CpuTimes>,
}

impl Default for CpuUsageProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl CpuUsageProvider {
    pub fn new() -> Self {
        let mut p = Self { prev: None };
        let _ = p.read_now().map(|t| p.prev = Some(t));
        p
    }

    fn read_now(&self) -> Option<CpuTimes> {
        let mut idle = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()? };
        Some(CpuTimes {
            idle: filetime_to_u64(idle),
            kernel: filetime_to_u64(kernel),
            user: filetime_to_u64(user),
        })
    }

    pub fn sample(&mut self) -> f32 {
        let Some(curr) = self.read_now() else {
            return 0.0;
        };
        let pct = match self.prev {
            Some(prev) => compute_cpu_usage(prev, curr),
            None => 0.0,
        };
        self.prev = Some(curr);
        pct
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compute_cpu_usage_normal_and_zero_delta() {
        let prev = CpuTimes { idle: 500, kernel: 1000, user: 0 };
        let curr = CpuTimes { idle: 750, kernel: 1500, user: 500 };
        let pct = compute_cpu_usage(prev, curr);
        assert!((pct - 75.0).abs() < 0.01, "got {pct}");
        assert_eq!(compute_cpu_usage(curr, curr), 0.0);
    }

    #[test]
    fn test_shorten_cpu_name() {
        assert_eq!(shorten_cpu_name("Intel(R) Core(TM) i5-14400F"), "i5-14400F");
        assert_eq!(
            shorten_cpu_name("AMD Ryzen 7 7800X3D 8-Core Processor"),
            "Ryzen 7 7800X3D"
        );
    }
}

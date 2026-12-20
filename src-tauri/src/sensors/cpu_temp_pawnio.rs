use crate::autostart::is_process_elevated;
use crate::sensors::power::{rapl_energy_unit_joules, rapl_power_watts};
use crate::sensors::TempStatus;
use libloading::Library;
use std::ffi::{c_char, c_void};
use std::path::PathBuf;
use std::time::Instant;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadAffinityMask};

const MSR_IA32_THERM_STATUS: u64 = 0x19C;
const MSR_IA32_TEMPERATURE_TARGET: u64 = 0x1A2;
const MSR_IA32_PACKAGE_THERM_STATUS: u64 = 0x1B1;
const MSR_RAPL_POWER_UNIT: u64 = 0x606;
const MSR_PKG_ENERGY_STATUS: u64 = 0x611;
const MSR_DRAM_ENERGY_STATUS: u64 = 0x619;

// Embed official signed IntelMSR.bin (5.4 KB) directly so single-file portable PulseBar.exe never loses it
const EMBEDDED_INTEL_MSR: &[u8] = include_bytes!("../../resources/IntelMSR.bin");

type PawnIoOpenFn = unsafe extern "system" fn(*mut *mut c_void) -> i32;
type PawnIoLoadFn = unsafe extern "system" fn(*mut c_void, *const u8, usize) -> i32;
type PawnIoExecuteFn = unsafe extern "system" fn(
    *mut c_void,
    *const c_char,
    *const u64,
    usize,
    *mut u64,
    usize,
    *mut usize,
) -> i32;
type PawnIoCloseFn = unsafe extern "system" fn(*mut c_void) -> i32;

#[derive(Debug, Clone, Copy)]
pub struct CpuTempReading {
    pub package_temp_c: Option<f32>,
    pub max_core_temp_c: Option<f32>,
    pub package_power_w: Option<f32>,
    pub dram_power_w: Option<f32>,
    pub status: TempStatus,
}

pub fn decode_tj_max(msr_1a2: u64) -> f32 {
    let tj = ((msr_1a2 >> 16) & 0xFF) as f32;
    if (50.0..=130.0).contains(&tj) {
        tj
    } else {
        100.0
    }
}

pub fn decode_therm_status(msr_val: u64, tj_max: f32) -> Option<f32> {
    if !tj_max.is_finite() || tj_max <= 0.0 {
        return None;
    }
    let valid = (msr_val & (1u64 << 31)) != 0;
    if !valid {
        return None;
    }
    let readout = ((msr_val >> 16) & 0x7F) as f32;
    if readout > tj_max {
        return None;
    }
    let temp = tj_max - readout;
    if (0.0..=130.0).contains(&temp) {
        Some(temp)
    } else {
        None
    }
}

struct ActivePawnIo {
    lib: Library,
    handle: *mut c_void,
    tj_max: f32,
    rapl_unit_j: Option<f64>,
    prev_pkg_energy: Option<(u32, Instant)>,
    prev_dram_energy: Option<(u32, Instant)>,
}

impl ActivePawnIo {
    fn read_msr(&self, msr: u64) -> Option<u64> {
        unsafe {
            let exec: libloading::Symbol<PawnIoExecuteFn> = self.lib.get(b"pawnio_execute\0").ok()?;
            let input = [msr];
            let mut output = [0u64; 1];
            let mut ret_size: usize = 0;
            let hr = exec(
                self.handle,
                b"ioctl_read_msr\0".as_ptr() as *const c_char,
                input.as_ptr(),
                1,
                output.as_mut_ptr(),
                1,
                &mut ret_size,
            );
            if hr >= 0 && ret_size >= 1 {
                Some(output[0])
            } else {
                None
            }
        }
    }
}

impl Drop for ActivePawnIo {
    fn drop(&mut self) {
        unsafe {
            if let Ok(close_fn) = self.lib.get::<PawnIoCloseFn>(b"pawnio_close\0") {
                let _ = close_fn(self.handle);
            }
        }
    }
}

pub struct PawnIoCpuTempProvider {
    resource_dirs: Vec<PathBuf>,
    active: Option<ActivePawnIo>,
    last_status: TempStatus,
}

// Handle is owned exclusively by the telemetry background thread.
unsafe impl Send for PawnIoCpuTempProvider {}

impl PawnIoCpuTempProvider {
    pub fn new(resource_dirs: Vec<PathBuf>) -> Self {
        let mut p = Self {
            resource_dirs,
            active: None,
            last_status: TempStatus::MissingPawnio,
        };
        p.reinitialize();
        p
    }

    fn find_intel_msr_blob(&self) -> Vec<u8> {
        let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".to_string());
        let mut candidates = vec![PathBuf::from(pf).join("PawnIO").join("IntelMSR.bin")];
        for dir in &self.resource_dirs {
            candidates.push(dir.join("IntelMSR.bin"));
            candidates.push(dir.join("resources").join("IntelMSR.bin"));
        }
        for path in candidates {
            if let Ok(bytes) = std::fs::read(&path) {
                if !bytes.is_empty() {
                    return bytes;
                }
            }
        }
        EMBEDDED_INTEL_MSR.to_vec()
    }

    pub fn reinitialize(&mut self) {
        self.active = None;
        if !is_process_elevated() {
            self.last_status = TempStatus::NotElevated;
            return;
        }

        let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".to_string());
        let dll_pf = PathBuf::from(&pf).join("PawnIO").join("PawnIOLib.dll");
        let lib = unsafe {
            Library::new(&dll_pf)
                .or_else(|_| Library::new(r"C:\Program Files\PawnIO\PawnIOLib.dll"))
                .or_else(|_| Library::new("PawnIOLib.dll"))
        };
        let Ok(lib) = lib else {
            self.last_status = TempStatus::MissingPawnio;
            return;
        };

        let blob = self.find_intel_msr_blob();
        if blob.is_empty() {
            self.last_status = TempStatus::MissingPawnio;
            return;
        }

        unsafe {
            let Ok(open_fn) = lib.get::<PawnIoOpenFn>(b"pawnio_open\0") else {
                self.last_status = TempStatus::MissingPawnio;
                return;
            };
            let Ok(load_fn) = lib.get::<PawnIoLoadFn>(b"pawnio_load\0") else {
                self.last_status = TempStatus::MissingPawnio;
                return;
            };

            let mut handle: *mut c_void = std::ptr::null_mut();
            let hr_open = open_fn(&mut handle);
            if hr_open < 0 || handle.is_null() {
                self.last_status = TempStatus::MissingPawnio;
                return;
            }

            let hr_load = load_fn(handle, blob.as_ptr(), blob.len());
            if hr_load < 0 {
                if let Ok(close_fn) = lib.get::<PawnIoCloseFn>(b"pawnio_close\0") {
                    let _ = close_fn(handle);
                }
                self.last_status = TempStatus::Unsupported;
                return;
            }

            let mut active = ActivePawnIo {
                lib,
                handle,
                tj_max: 100.0,
                rapl_unit_j: None,
                prev_pkg_energy: None,
                prev_dram_energy: None,
            };
            if let Some(target_msr) = active.read_msr(MSR_IA32_TEMPERATURE_TARGET) {
                active.tj_max = decode_tj_max(target_msr);
            }
            if let Some(unit_msr) = active.read_msr(MSR_RAPL_POWER_UNIT) {
                active.rapl_unit_j = rapl_energy_unit_joules(unit_msr);
            }
            let now = Instant::now();
            if let Some(pkg_e) = active.read_msr(MSR_PKG_ENERGY_STATUS) {
                active.prev_pkg_energy = Some((pkg_e as u32, now));
            }
            if let Some(dram_e) = active.read_msr(MSR_DRAM_ENERGY_STATUS) {
                if dram_e != 0 {
                    active.prev_dram_energy = Some((dram_e as u32, now));
                }
            }
            self.active = Some(active);
            self.last_status = TempStatus::Ok;
        }
    }

    pub fn sample(&mut self) -> CpuTempReading {
        let Some(active) = &mut self.active else {
            return CpuTempReading {
                package_temp_c: None,
                max_core_temp_c: None,
                package_power_w: None,
                dram_power_w: None,
                status: self.last_status,
            };
        };

        let package = active
            .read_msr(MSR_IA32_PACKAGE_THERM_STATUS)
            .and_then(|v| decode_therm_status(v, active.tj_max));

        let mut package_power_w = None;
        let mut dram_power_w = None;
        if let Some(unit_j) = active.rapl_unit_j {
            let now = Instant::now();
            if let Some(pkg_msr) = active.read_msr(MSR_PKG_ENERGY_STATUS) {
                let raw = pkg_msr as u32;
                if let Some((prev, prev_ts)) = active.prev_pkg_energy {
                    let dt = now.duration_since(prev_ts).as_secs_f64();
                    package_power_w = rapl_power_watts(prev, raw, unit_j, dt);
                }
                active.prev_pkg_energy = Some((raw, now));
            }
            if let Some(dram_msr) = active.read_msr(MSR_DRAM_ENERGY_STATUS) {
                let raw = dram_msr as u32;
                if raw != 0 {
                    if let Some((prev, prev_ts)) = active.prev_dram_energy {
                        let dt = now.duration_since(prev_ts).as_secs_f64();
                        dram_power_w = rapl_power_watts(prev, raw, unit_j, dt);
                    }
                    active.prev_dram_energy = Some((raw, now));
                }
            }
        }

        let cpu_count = std::thread::available_parallelism()
            .map(|n| n.get().min(64))
            .unwrap_or(1);

        let mut max_core: Option<f32> = None;
        unsafe {
            let thread = GetCurrentThread();
            let orig_mask = SetThreadAffinityMask(thread, 1usize);
            for core_idx in 0..cpu_count {
                let mask = 1usize << core_idx;
                if SetThreadAffinityMask(thread, mask) != 0 {
                    if let Some(t) = active
                        .read_msr(MSR_IA32_THERM_STATUS)
                        .and_then(|v| decode_therm_status(v, active.tj_max))
                    {
                        max_core = Some(match max_core {
                            Some(prev) => prev.max(t),
                            None => t,
                        });
                    }
                }
            }
            if orig_mask != 0 {
                let _ = SetThreadAffinityMask(thread, orig_mask);
            }
        }

        let primary = package.or(max_core);
        let status = if primary.is_some() {
            TempStatus::Ok
        } else {
            TempStatus::Unsupported
        };

        CpuTempReading {
            package_temp_c: primary,
            max_core_temp_c: max_core.or(package),
            package_power_w,
            dram_power_w,
            status,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_decode_intel_msr_handles_invalid_and_edge_values() {
        assert_eq!(decode_tj_max(0x0000_0000_0064_0000), 100.0);
        assert_eq!(decode_tj_max(0), 100.0);
        let valid_msr: u64 = (1u64 << 31) | (52u64 << 16);
        assert_eq!(decode_therm_status(valid_msr, 100.0), Some(48.0));
        assert_eq!(decode_therm_status(52u64 << 16, 100.0), None);
        let over_msr: u64 = (1u64 << 31) | (120u64 << 16);
        assert_eq!(decode_therm_status(over_msr, 100.0), None);
        // Review I1: tj_max <= 0 or NaN must never return Some(0.0)
        assert_eq!(decode_therm_status(1u64 << 31, 0.0), None);
        assert_eq!(decode_therm_status(1u64 << 31, f32::NAN), None);
    }

    #[test]
    fn test_embedded_intel_msr_blob_is_always_available() {
        assert!(EMBEDDED_INTEL_MSR.len() > 1000);
        let text = String::from_utf8_lossy(EMBEDDED_INTEL_MSR);
        assert!(text.contains("ioctl_read_msr"));
    }
}

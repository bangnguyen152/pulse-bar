use crate::autostart::is_process_elevated;
use crate::sensors::power::{rapl_energy_unit_joules, rapl_power_watts};
use crate::sensors::TempStatus;
use libloading::Library;
use std::ffi::{c_char, c_void};
use std::path::PathBuf;
use std::time::Instant;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadAffinityMask};

// Intel MSRs
const MSR_IA32_THERM_STATUS: u64 = 0x19C;
const MSR_IA32_TEMPERATURE_TARGET: u64 = 0x1A2;
const MSR_IA32_PACKAGE_THERM_STATUS: u64 = 0x1B1;
const MSR_INTEL_RAPL_POWER_UNIT: u64 = 0x606;
const MSR_INTEL_PKG_ENERGY_STATUS: u64 = 0x611;
const MSR_INTEL_DRAM_ENERGY_STATUS: u64 = 0x619;

// AMD Family 17h / 19h / 1Ah (Ryzen Zen 1..5) SMN & RAPL MSRs
const SMN_AMD_F17H_THM_TCON_CUR_TMP: u64 = 0x0005_9800;
const MSR_AMD_RAPL_POWER_UNIT: u64 = 0xC001_0299;
const MSR_AMD_PKG_ENERGY_STATUS: u64 = 0xC001_029B;

// Embed official signed PawnIO modules directly inside PulseBar.exe (zero external files needed)
const EMBEDDED_INTEL_MSR: &[u8] = include_bytes!("../../resources/IntelMSR.bin");
const EMBEDDED_AMD_FAM17: &[u8] = include_bytes!("../../resources/AMDFamily17.bin");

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuVendor {
    Intel,
    Amd,
    Other,
}

pub fn detect_cpu_vendor() -> CpuVendor {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        #[cfg(target_arch = "x86_64")]
        let res = std::arch::x86_64::__cpuid(0);
        #[cfg(target_arch = "x86")]
        let res = std::arch::x86::__cpuid(0);
        let mut bytes = [0u8; 12];
        bytes[0..4].copy_from_slice(&res.ebx.to_le_bytes());
        bytes[4..8].copy_from_slice(&res.edx.to_le_bytes());
        bytes[8..12].copy_from_slice(&res.ecx.to_le_bytes());
        return match &bytes {
            b"GenuineIntel" => CpuVendor::Intel,
            b"AuthenticAMD" => CpuVendor::Amd,
            _ => CpuVendor::Other,
        };
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    CpuVendor::Other
}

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

/// Decodes AMD Family 17h/19h/1Ah THM_TCON_CUR_TMP (SMN 0x00059800).
/// Bits 31:21 = 11-bit raw temp in 0.125°C steps; bit 19 = RANGE_SEL (-49°C offset when set).
pub fn decode_amd_f17h_tctl(raw_smn: u32) -> Option<f32> {
    if raw_smn == 0 || raw_smn == u32::MAX {
        return None;
    }
    let cur_tmp = (raw_smn >> 21) as f32 * 0.125;
    let range_sel = (raw_smn & (1u32 << 19)) != 0;
    let temp = if range_sel { cur_tmp - 49.0 } else { cur_tmp };
    if temp.is_finite() && (0.0..=125.0).contains(&temp) {
        Some(temp)
    } else {
        None
    }
}

struct ActivePawnIo {
    vendor: CpuVendor,
    lib: Library,
    handle: *mut c_void,
    tj_max: f32,
    rapl_unit_j: Option<f64>,
    prev_pkg_energy: Option<(u32, Instant)>,
    prev_dram_energy: Option<(u32, Instant)>,
}

impl ActivePawnIo {
    fn execute_u64(&self, ioctl_name: &[u8], arg: u64) -> Option<u64> {
        unsafe {
            let exec: libloading::Symbol<PawnIoExecuteFn> =
                self.lib.get(b"pawnio_execute\0").ok()?;
            let input = [arg];
            let mut output = [0u64; 1];
            let mut ret_size: usize = 0;
            let hr = exec(
                self.handle,
                ioctl_name.as_ptr() as *const c_char,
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

    fn read_msr(&self, msr: u64) -> Option<u64> {
        self.execute_u64(b"ioctl_read_msr\0", msr)
    }

    fn read_smn(&self, addr: u64) -> Option<u32> {
        self.execute_u64(b"ioctl_read_smn\0", addr).map(|v| v as u32)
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
    vendor: CpuVendor,
    resource_dirs: Vec<PathBuf>,
    active: Option<ActivePawnIo>,
    last_status: TempStatus,
}

unsafe impl Send for PawnIoCpuTempProvider {}

impl PawnIoCpuTempProvider {
    pub fn new(resource_dirs: Vec<PathBuf>) -> Self {
        let mut p = Self {
            vendor: detect_cpu_vendor(),
            resource_dirs,
            active: None,
            last_status: TempStatus::MissingPawnio,
        };
        p.reinitialize();
        p
    }

    fn find_module_blob(&self) -> Option<Vec<u8>> {
        let (filename, embedded): (&str, &[u8]) = match self.vendor {
            CpuVendor::Intel => ("IntelMSR.bin", EMBEDDED_INTEL_MSR),
            CpuVendor::Amd => ("AMDFamily17.bin", EMBEDDED_AMD_FAM17),
            CpuVendor::Other => return None,
        };

        let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".to_string());
        let mut candidates = vec![PathBuf::from(pf).join("PawnIO").join(filename)];
        for dir in &self.resource_dirs {
            candidates.push(dir.join(filename));
            candidates.push(dir.join("resources").join(filename));
        }
        for path in candidates {
            if let Ok(bytes) = std::fs::read(&path) {
                if !bytes.is_empty() {
                    return Some(bytes);
                }
            }
        }
        Some(embedded.to_vec())
    }

    pub fn reinitialize(&mut self) {
        self.active = None;
        if self.vendor == CpuVendor::Other {
            self.last_status = TempStatus::Unsupported;
            return;
        }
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

        let Some(blob) = self.find_module_blob() else {
            self.last_status = TempStatus::Unsupported;
            return;
        };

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
                vendor: self.vendor,
                lib,
                handle,
                tj_max: 100.0,
                rapl_unit_j: None,
                prev_pkg_energy: None,
                prev_dram_energy: None,
            };

            let now = Instant::now();
            match self.vendor {
                CpuVendor::Intel => {
                    if let Some(target_msr) = active.read_msr(MSR_IA32_TEMPERATURE_TARGET) {
                        active.tj_max = decode_tj_max(target_msr);
                    }
                    if let Some(unit_msr) = active.read_msr(MSR_INTEL_RAPL_POWER_UNIT) {
                        active.rapl_unit_j = rapl_energy_unit_joules(unit_msr);
                    }
                    if let Some(pkg_e) = active.read_msr(MSR_INTEL_PKG_ENERGY_STATUS) {
                        active.prev_pkg_energy = Some((pkg_e as u32, now));
                    }
                    if let Some(dram_e) = active.read_msr(MSR_INTEL_DRAM_ENERGY_STATUS) {
                        if dram_e != 0 {
                            active.prev_dram_energy = Some((dram_e as u32, now));
                        }
                    }
                }
                CpuVendor::Amd => {
                    if let Some(unit_msr) = active.read_msr(MSR_AMD_RAPL_POWER_UNIT) {
                        active.rapl_unit_j = rapl_energy_unit_joules(unit_msr);
                    }
                    if let Some(pkg_e) = active.read_msr(MSR_AMD_PKG_ENERGY_STATUS) {
                        active.prev_pkg_energy = Some((pkg_e as u32, now));
                    }
                }
                CpuVendor::Other => {}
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

        match active.vendor {
            CpuVendor::Intel => Self::sample_intel(active),
            CpuVendor::Amd => Self::sample_amd(active),
            CpuVendor::Other => CpuTempReading {
                package_temp_c: None,
                max_core_temp_c: None,
                package_power_w: None,
                dram_power_w: None,
                status: TempStatus::Unsupported,
            },
        }
    }

    fn sample_intel(active: &mut ActivePawnIo) -> CpuTempReading {
        let package = active
            .read_msr(MSR_IA32_PACKAGE_THERM_STATUS)
            .and_then(|v| decode_therm_status(v, active.tj_max));

        let mut package_power_w = None;
        let mut dram_power_w = None;
        if let Some(unit_j) = active.rapl_unit_j {
            let now = Instant::now();
            if let Some(pkg_msr) = active.read_msr(MSR_INTEL_PKG_ENERGY_STATUS) {
                let raw = pkg_msr as u32;
                if let Some((prev, prev_ts)) = active.prev_pkg_energy {
                    let dt = now.duration_since(prev_ts).as_secs_f64();
                    package_power_w = rapl_power_watts(prev, raw, unit_j, dt);
                }
                active.prev_pkg_energy = Some((raw, now));
            }
            if let Some(dram_msr) = active.read_msr(MSR_INTEL_DRAM_ENERGY_STATUS) {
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
            .map(|n| n.get().min(usize::BITS as usize))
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

    fn sample_amd(active: &mut ActivePawnIo) -> CpuTempReading {
        let tctl = active
            .read_smn(SMN_AMD_F17H_THM_TCON_CUR_TMP)
            .and_then(decode_amd_f17h_tctl);

        let mut package_power_w = None;
        if let Some(unit_j) = active.rapl_unit_j {
            let now = Instant::now();
            if let Some(pkg_msr) = active.read_msr(MSR_AMD_PKG_ENERGY_STATUS) {
                let raw = pkg_msr as u32;
                if let Some((prev, prev_ts)) = active.prev_pkg_energy {
                    let dt = now.duration_since(prev_ts).as_secs_f64();
                    package_power_w = rapl_power_watts(prev, raw, unit_j, dt);
                }
                active.prev_pkg_energy = Some((raw, now));
            }
        }

        let status = if tctl.is_some() {
            TempStatus::Ok
        } else {
            TempStatus::Unsupported
        };

        CpuTempReading {
            package_temp_c: tctl,
            max_core_temp_c: tctl,
            package_power_w,
            dram_power_w: None,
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
        assert_eq!(decode_therm_status(1u64 << 31, 0.0), None);
        assert_eq!(decode_therm_status(1u64 << 31, f32::NAN), None);
    }

    #[test]
    fn test_decode_amd_f17h_tctl_normal_and_range_sel() {
        // 50°C without RANGE_SEL: 50 / 0.125 = 400 -> 400 << 21
        assert_eq!(decode_amd_f17h_tctl(400u32 << 21), Some(50.0));
        // 50°C with RANGE_SEL (-49°C offset): (50 + 49) / 0.125 = 792 -> (792 << 21) | (1 << 19)
        assert_eq!(
            decode_amd_f17h_tctl((792u32 << 21) | (1u32 << 19)),
            Some(50.0)
        );
        assert_eq!(decode_amd_f17h_tctl(0), None);
        assert_eq!(decode_amd_f17h_tctl(u32::MAX), None);
    }

    #[test]
    fn test_embedded_intel_and_amd_blobs_are_always_available() {
        assert!(EMBEDDED_INTEL_MSR.len() > 1000);
        assert!(String::from_utf8_lossy(EMBEDDED_INTEL_MSR).contains("ioctl_read_msr"));
        assert!(EMBEDDED_AMD_FAM17.len() > 1000);
        let amd_str = String::from_utf8_lossy(EMBEDDED_AMD_FAM17);
        assert!(amd_str.contains("ioctl_read_smn"));
        assert!(amd_str.contains("ioctl_read_msr"));
    }
}

use crate::sensors::{GpuMetrics, GpuStatus};
use libloading::Library;
use std::ffi::{c_char, c_void, CStr};

type NvmlReturn = i32;
type NvmlDevice = *mut c_void;

const NVML_SUCCESS: NvmlReturn = 0;
const NVML_TEMPERATURE_GPU: u32 = 0;

#[repr(C)]
#[derive(Default)]
struct NvmlUtilization {
    gpu: u32,
    memory: u32,
}

#[repr(C)]
#[derive(Default)]
struct NvmlMemory {
    total: u64,
    free: u64,
    used: u64,
}

pub trait GpuProvider: Send {
    fn sample(&mut self) -> GpuMetrics;
}

pub fn shorten_gpu_name(raw: &str) -> String {
    let s = raw
        .replace("NVIDIA GeForce ", "")
        .replace("NVIDIA ", "")
        .replace("AMD Radeon ", "RX ")
        .trim()
        .to_string();
    if s.is_empty() {
        "GPU".to_string()
    } else {
        s
    }
}

pub struct NvmlGpuProvider {
    lib: Library,
    device: NvmlDevice,
    short_name: String,
}

// NVML device handles are safe to use across threads per NVIDIA NVML API spec.
unsafe impl Send for NvmlGpuProvider {}

impl NvmlGpuProvider {
    pub fn try_new() -> Option<Self> {
        let lib = unsafe {
            Library::new("C:\\Windows\\System32\\nvml.dll")
                .or_else(|_| Library::new("nvml.dll"))
                .ok()?
        };

        unsafe {
            let init: libloading::Symbol<unsafe extern "C" fn() -> NvmlReturn> =
                lib.get(b"nvmlInit_v2\0").ok()?;
            if init() != NVML_SUCCESS {
                return None;
            }

            let get_handle: libloading::Symbol<
                unsafe extern "C" fn(u32, *mut NvmlDevice) -> NvmlReturn,
            > = lib.get(b"nvmlDeviceGetHandleByIndex_v2\0").ok()?;
            let mut device: NvmlDevice = std::ptr::null_mut();
            if get_handle(0, &mut device) != NVML_SUCCESS || device.is_null() {
                if let Ok(shutdown) = lib.get::<unsafe extern "C" fn() -> NvmlReturn>(b"nvmlShutdown\0") {
                    let _ = shutdown();
                }
                return None;
            }

            let mut name_buf = [0i8; 96];
            let short_name = if let Ok(get_name) = lib.get::<
                unsafe extern "C" fn(NvmlDevice, *mut c_char, u32) -> NvmlReturn,
            >(b"nvmlDeviceGetName\0")
            {
                if get_name(device, name_buf.as_mut_ptr(), name_buf.len() as u32) == NVML_SUCCESS {
                    let raw = CStr::from_ptr(name_buf.as_ptr()).to_string_lossy();
                    shorten_gpu_name(&raw)
                } else {
                    "NVIDIA GPU".to_string()
                }
            } else {
                "NVIDIA GPU".to_string()
            };

            Some(Self {
                lib,
                device,
                short_name,
            })
        }
    }
}

impl Drop for NvmlGpuProvider {
    fn drop(&mut self) {
        unsafe {
            if let Ok(shutdown) =
                self.lib.get::<unsafe extern "C" fn() -> NvmlReturn>(b"nvmlShutdown\0")
            {
                let _ = shutdown();
            }
        }
    }
}

impl GpuProvider for NvmlGpuProvider {
    fn sample(&mut self) -> GpuMetrics {
        unsafe {
            let mut util = NvmlUtilization::default();
            let usage_pct = self
                .lib
                .get::<unsafe extern "C" fn(NvmlDevice, *mut NvmlUtilization) -> NvmlReturn>(
                    b"nvmlDeviceGetUtilizationRates\0",
                )
                .ok()
                .and_then(|f| {
                    if f(self.device, &mut util) == NVML_SUCCESS {
                        Some((util.gpu as f32).clamp(0.0, 100.0))
                    } else {
                        None
                    }
                });

            let mut temp: u32 = 0;
            let temp_c = self
                .lib
                .get::<unsafe extern "C" fn(NvmlDevice, u32, *mut u32) -> NvmlReturn>(
                    b"nvmlDeviceGetTemperature\0",
                )
                .ok()
                .and_then(|f| {
                    if f(self.device, NVML_TEMPERATURE_GPU, &mut temp) == NVML_SUCCESS {
                        Some(temp as f32)
                    } else {
                        None
                    }
                });

            let mut mem = NvmlMemory::default();
            let (vram_used_mb, vram_total_mb) = self
                .lib
                .get::<unsafe extern "C" fn(NvmlDevice, *mut NvmlMemory) -> NvmlReturn>(
                    b"nvmlDeviceGetMemoryInfo\0",
                )
                .ok()
                .and_then(|f| {
                    if f(self.device, &mut mem) == NVML_SUCCESS {
                        Some((Some(mem.used / (1024 * 1024)), Some(mem.total / (1024 * 1024))))
                    } else {
                        None
                    }
                })
                .unwrap_or((None, None));

            let mut power_mw: u32 = 0;
            let power_w = self
                .lib
                .get::<unsafe extern "C" fn(NvmlDevice, *mut u32) -> NvmlReturn>(
                    b"nvmlDeviceGetPowerUsage\0",
                )
                .ok()
                .and_then(|f| {
                    if f(self.device, &mut power_mw) == NVML_SUCCESS {
                        Some(power_mw as f32 / 1000.0)
                    } else {
                        None
                    }
                });

            let mut fan: u32 = 0;
            let fan_pct = self
                .lib
                .get::<unsafe extern "C" fn(NvmlDevice, *mut u32) -> NvmlReturn>(
                    b"nvmlDeviceGetFanSpeed\0",
                )
                .ok()
                .and_then(|f| {
                    if f(self.device, &mut fan) == NVML_SUCCESS {
                        Some(fan)
                    } else {
                        None
                    }
                });

            let status = if usage_pct.is_some() || temp_c.is_some() {
                GpuStatus::Ok
            } else {
                GpuStatus::Unavailable
            };

            GpuMetrics {
                name: self.short_name.clone(),
                usage_pct,
                temp_c,
                vram_used_mb,
                vram_total_mb,
                power_w,
                fan_pct,
                status,
            }
        }
    }
}

pub struct NullGpuProvider;

impl GpuProvider for NullGpuProvider {
    fn sample(&mut self) -> GpuMetrics {
        GpuMetrics {
            name: "GPU".to_string(),
            usage_pct: None,
            temp_c: None,
            vram_used_mb: None,
            vram_total_mb: None,
            power_w: None,
            fan_pct: None,
            status: GpuStatus::Unavailable,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_shorten_gpu_name() {
        assert_eq!(
            shorten_gpu_name("NVIDIA GeForce GTX 1660 SUPER"),
            "GTX 1660 SUPER"
        );
    }

    #[test]
    fn test_nvml_provider_reads_local_gtx_or_degrades() {
        if let Some(mut p) = NvmlGpuProvider::try_new() {
            let m = p.sample();
            assert_eq!(m.status, GpuStatus::Ok);
            let t = m.temp_c.expect("expected live GPU temp from NVML");
            assert!((15.0..=110.0).contains(&t), "unexpected GPU temp {t}");
            assert!(m.vram_total_mb.unwrap_or(0) > 0);
        }
    }
}

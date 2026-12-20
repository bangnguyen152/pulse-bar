use crate::sensors::gpu_nvml::{shorten_gpu_name, GpuProvider};
use crate::sensors::{GpuMetrics, GpuStatus};
use libloading::Library;
use std::alloc::{alloc, Layout};
use std::ffi::{c_char, c_int, c_void, CStr};

const ADL_OK: c_int = 0;
const ADL_MAX_PATH: usize = 256;
const ADL_PMLOG_MAX_SENSORS: usize = 256;

// ADL PMLog sensor IDs (from AMD ADL SDK adl_defines.h)
const ADL_PMLOG_TEMPERATURE_EDGE: usize = 7;
const ADL_PMLOG_FAN_PERCENTAGE: usize = 16;
const ADL_PMLOG_INFO_ACTIVITY_GFX: usize = 19;
const ADL_PMLOG_ASIC_POWER: usize = 26;
const ADL_PMLOG_BOARD_POWER: usize = 33;

// OverdriveN fallback temperature type
const ADL_DL_THERMAL_DOMAIN_GPU: c_int = 1;

#[repr(C)]
#[derive(Clone, Copy)]
struct AdlAdapterInfo {
    size: c_int,
    adapter_index: c_int,
    udid: [c_char; ADL_MAX_PATH],
    bus_number: c_int,
    device_number: c_int,
    function_number: c_int,
    vendor_id: c_int,
    adapter_name: [c_char; ADL_MAX_PATH],
    display_name: [c_char; ADL_MAX_PATH],
    present: c_int,
    exist: c_int,
    driver_path: [c_char; ADL_MAX_PATH],
    driver_path_ext: [c_char; ADL_MAX_PATH],
    pnp_string: [c_char; ADL_MAX_PATH],
    os_display_index: c_int,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AdlSingleSensorData {
    supported: c_int,
    value: c_int,
}

#[repr(C)]
struct AdlPmLogDataOutput {
    size: c_int,
    sensors: [AdlSingleSensorData; ADL_PMLOG_MAX_SENSORS],
}

#[repr(C)]
#[derive(Default)]
struct AdlOdNPerformanceStatus {
    core_clock: c_int,
    memory_clock: c_int,
    dcc_clock: c_int,
    uvd_clock: c_int,
    vce_clock: c_int,
    current_gfx_power_level: c_int,
    current_core_perf_level: c_int,
    current_memory_perf_level: c_int,
    current_bus_speed: c_int,
    current_bus_lanes: c_int,
    maximum_bus_lanes: c_int,
    vddc: c_int,
    vddci: c_int,
    gpu_activity_percent: c_int,
}

#[repr(C)]
struct AdlMemoryInfo2 {
    memory_size: i64,
    memory_type: [c_char; 256],
    memory_bandwidth: i64,
    hyper_memory_size: i64,
    invisible_memory_size: i64,
    visible_memory_size: i64,
}

type AdlMainMallocCallback = unsafe extern "C" fn(c_int) -> *mut c_void;

unsafe extern "C" fn adl_malloc(size: c_int) -> *mut c_void {
    if size <= 0 {
        return std::ptr::null_mut();
    }
    let Ok(layout) = Layout::from_size_align(size as usize, 8) else {
        return std::ptr::null_mut();
    };
    alloc(layout) as *mut c_void
}

pub fn decode_adl_millidegrees(raw: c_int) -> Option<f32> {
    let c = if raw > 1000 {
        raw as f32 / 1000.0
    } else {
        raw as f32
    };
    if c.is_finite() && (1.0..=125.0).contains(&c) {
        Some(c)
    } else {
        None
    }
}

pub struct AmdAdlGpuProvider {
    lib: Library,
    ctx: *mut c_void,
    adapter_index: c_int,
    short_name: String,
    vram_total_mb: Option<u64>,
}

unsafe impl Send for AmdAdlGpuProvider {}

impl AmdAdlGpuProvider {
    pub fn try_new() -> Option<Self> {
        let lib = unsafe {
            Library::new("atiadlxx.dll")
                .or_else(|_| Library::new("C:\\Windows\\System32\\atiadlxx.dll"))
                .ok()?
        };

        unsafe {
            let create: libloading::Symbol<
                unsafe extern "C" fn(AdlMainMallocCallback, c_int, *mut *mut c_void) -> c_int,
            > = lib.get(b"ADL2_Main_Control_Create\0").ok()?;
            let mut ctx: *mut c_void = std::ptr::null_mut();
            if create(adl_malloc, 1, &mut ctx) != ADL_OK || ctx.is_null() {
                return None;
            }

            let num_fn: libloading::Symbol<unsafe extern "C" fn(*mut c_void, *mut c_int) -> c_int> =
                lib.get(b"ADL2_Adapter_NumberOfAdapters_Get\0").ok()?;
            let mut count: c_int = 0;
            if num_fn(ctx, &mut count) != ADL_OK || count <= 0 {
                Self::destroy_ctx(&lib, ctx);
                return None;
            }

            let info_fn: libloading::Symbol<
                unsafe extern "C" fn(*mut c_void, *mut AdlAdapterInfo, c_int) -> c_int,
            > = lib.get(b"ADL2_Adapter_AdapterInfo_Get\0").ok()?;

            let mut infos = vec![std::mem::zeroed::<AdlAdapterInfo>(); count as usize];
            let byte_size = (count as usize * std::mem::size_of::<AdlAdapterInfo>()) as c_int;
            if info_fn(ctx, infos.as_mut_ptr(), byte_size) != ADL_OK {
                Self::destroy_ctx(&lib, ctx);
                return None;
            }

            // Pick first active AMD adapter (VendorID 0x1002 = 4098)
            let chosen = infos
                .iter()
                .find(|a| a.vendor_id == 0x1002 && a.exist != 0)
                .or_else(|| infos.iter().find(|a| a.vendor_id == 0x1002))?;

            let raw_name = CStr::from_ptr(chosen.adapter_name.as_ptr()).to_string_lossy();
            let short_name = shorten_gpu_name(&raw_name);
            let adapter_index = chosen.adapter_index;

            let mut vram_total_mb = None;
            if let Ok(mem_fn) = lib.get::<unsafe extern "C" fn(*mut c_void, c_int, *mut AdlMemoryInfo2) -> c_int>(
                b"ADL2_Adapter_MemoryInfo2_Get\0",
            ) {
                let mut mi: AdlMemoryInfo2 = std::mem::zeroed();
                if mem_fn(ctx, adapter_index, &mut mi) == ADL_OK && mi.memory_size > 0 {
                    vram_total_mb = Some((mi.memory_size as u64) / (1024 * 1024));
                }
            }

            Some(Self {
                lib,
                ctx,
                adapter_index,
                short_name,
                vram_total_mb,
            })
        }
    }

    unsafe fn destroy_ctx(lib: &Library, ctx: *mut c_void) {
        if let Ok(destroy) =
            lib.get::<unsafe extern "C" fn(*mut c_void) -> c_int>(b"ADL2_Main_Control_Destroy\0")
        {
            let _ = destroy(ctx);
        }
    }
}

impl Drop for AmdAdlGpuProvider {
    fn drop(&mut self) {
        unsafe {
            Self::destroy_ctx(&self.lib, self.ctx);
        }
    }
}

impl GpuProvider for AmdAdlGpuProvider {
    fn sample(&mut self) -> GpuMetrics {
        let mut usage_pct: Option<f32> = None;
        let mut temp_c: Option<f32> = None;
        let mut power_w: Option<f32> = None;
        let mut fan_pct: Option<u32> = None;
        let mut vram_used_mb: Option<u64> = None;

        unsafe {
            // 1) Try modern PMLog (RDNA RX 5000/6000/7000/8000 & Ryzen APUs)
            if let Ok(pmlog_fn) = libloading::Library::get::<
                unsafe extern "C" fn(*mut c_void, c_int, *mut AdlPmLogDataOutput) -> c_int,
            >(&self.lib, b"ADL2_New_QueryPMLogData_Get\0")
            {
                let mut out = AdlPmLogDataOutput {
                    size: std::mem::size_of::<AdlPmLogDataOutput>() as c_int,
                    sensors: [AdlSingleSensorData::default(); ADL_PMLOG_MAX_SENSORS],
                };
                if pmlog_fn(self.ctx, self.adapter_index, &mut out) == ADL_OK {
                    let s_temp = out.sensors[ADL_PMLOG_TEMPERATURE_EDGE];
                    if s_temp.supported != 0 {
                        temp_c = decode_adl_millidegrees(s_temp.value);
                    }
                    let s_gfx = out.sensors[ADL_PMLOG_INFO_ACTIVITY_GFX];
                    if s_gfx.supported != 0 {
                        usage_pct = Some((s_gfx.value as f32).clamp(0.0, 100.0));
                    }
                    let s_board = out.sensors[ADL_PMLOG_BOARD_POWER];
                    let s_asic = out.sensors[ADL_PMLOG_ASIC_POWER];
                    if s_board.supported != 0 && s_board.value >= 0 {
                        power_w = Some(s_board.value as f32);
                    } else if s_asic.supported != 0 && s_asic.value >= 0 {
                        power_w = Some(s_asic.value as f32);
                    }
                    let s_fan = out.sensors[ADL_PMLOG_FAN_PERCENTAGE];
                    if s_fan.supported != 0 && s_fan.value >= 0 {
                        fan_pct = Some((s_fan.value as u32).min(100));
                    }
                }
            }

            // 2) Fallback to OverdriveN for older Polaris/Vega GPUs
            if temp_c.is_none() {
                if let Ok(temp_fn) = self.lib.get::<
                    unsafe extern "C" fn(*mut c_void, c_int, c_int, *mut c_int) -> c_int,
                >(b"ADL2_OverdriveN_Temperature_Get\0")
                {
                    let mut raw_t: c_int = 0;
                    if temp_fn(self.ctx, self.adapter_index, ADL_DL_THERMAL_DOMAIN_GPU, &mut raw_t)
                        == ADL_OK
                    {
                        temp_c = decode_adl_millidegrees(raw_t);
                    }
                }
            }

            if usage_pct.is_none() {
                if let Ok(perf_fn) = self.lib.get::<
                    unsafe extern "C" fn(*mut c_void, c_int, *mut AdlOdNPerformanceStatus) -> c_int,
                >(b"ADL2_OverdriveN_PerformanceStatus_Get\0")
                {
                    let mut st = AdlOdNPerformanceStatus::default();
                    if perf_fn(self.ctx, self.adapter_index, &mut st) == ADL_OK {
                        usage_pct = Some((st.gpu_activity_percent as f32).clamp(0.0, 100.0));
                    }
                }
            }

            // 3) Dedicated VRAM usage
            if let Ok(vram_fn) = self.lib.get::<
                unsafe extern "C" fn(*mut c_void, c_int, *mut c_int) -> c_int,
            >(b"ADL2_Adapter_DedicatedVRAMUsage_Get\0")
            {
                let mut used_mb: c_int = 0;
                if vram_fn(self.ctx, self.adapter_index, &mut used_mb) == ADL_OK && used_mb >= 0 {
                    vram_used_mb = Some(used_mb as u64);
                }
            }
        }

        let status = if temp_c.is_some() || usage_pct.is_some() {
            GpuStatus::Ok
        } else {
            GpuStatus::Unavailable
        };

        GpuMetrics {
            name: self.short_name.clone(),
            usage_pct,
            temp_c,
            vram_used_mb,
            vram_total_mb: self.vram_total_mb,
            power_w,
            fan_pct,
            status,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_decode_adl_millidegrees_and_degrees() {
        assert_eq!(decode_adl_millidegrees(54000), Some(54.0));
        assert_eq!(decode_adl_millidegrees(62), Some(62.0));
        assert_eq!(decode_adl_millidegrees(0), None);
        assert_eq!(decode_adl_millidegrees(-10), None);
    }
}

pub mod cpu_temp;
pub mod cpu_temp_pawnio;
pub mod cpu_usage;
pub mod gpu_amd;
pub mod gpu_nvml;
pub mod power;
pub mod ram;

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TempStatus {
    Ok,
    MissingPawnio,
    /// The elevated reader is not installed, so there is no temperature yet.
    SensorOff,
    /// The reader is installed but has not answered (yet).
    Waiting,
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuStatus {
    Ok,
    Unavailable,
}

#[derive(Debug, Clone, Serialize)]
pub struct CpuMetrics {
    pub name: String,
    pub usage_pct: f32,
    pub temp_c: Option<f32>,
    pub max_core_temp_c: Option<f32>,
    pub temp_status: TempStatus,
}

#[derive(Debug, Clone, Serialize)]
pub struct RamMetrics {
    pub usage_pct: f32,
    pub used_gb: f32,
    pub total_gb: f32,
    pub available_gb: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct GpuMetrics {
    pub name: String,
    pub usage_pct: Option<f32>,
    pub temp_c: Option<f32>,
    pub vram_used_mb: Option<u64>,
    pub vram_total_mb: Option<u64>,
    pub power_w: Option<f32>,
    pub fan_pct: Option<u32>,
    pub status: GpuStatus,
}

#[derive(Debug, Clone, Serialize)]
pub struct TelemetrySnapshot {
    pub timestamp_ms: u64,
    pub cpu: CpuMetrics,
    pub ram: RamMetrics,
    pub gpu: GpuMetrics,
    pub power: power::PowerMetrics,
}

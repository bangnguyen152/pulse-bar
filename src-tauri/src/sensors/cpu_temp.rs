use crate::sensor_host::{self, SensorClient};
use crate::sensors::cpu_temp_pawnio::{CpuTempReading, PawnIoCpuTempProvider};
use crate::sensors::TempStatus;
use crate::winutil::is_process_elevated;

/// Where the app gets CPU temperature from: the installed reader if it answers, otherwise the
/// driver directly when someone started PulseBar as administrator themselves.
pub struct CpuTempSource {
    client: SensorClient,
    direct: Option<PawnIoCpuTempProvider>,
    elevated: bool,
}

impl CpuTempSource {
    pub fn new() -> Self {
        Self { client: SensorClient::default(), direct: None, elevated: is_process_elevated() }
    }

    pub fn recheck(&mut self) {
        self.direct = None;
    }

    pub fn sample(&mut self) -> CpuTempReading {
        if let Some(reading) = self.client.sample() {
            self.direct = None;
            return reading;
        }
        if self.elevated {
            return self.direct.get_or_insert_with(PawnIoCpuTempProvider::new).sample();
        }
        CpuTempReading {
            package_temp_c: None,
            max_core_temp_c: None,
            package_power_w: None,
            dram_power_w: None,
            status: if sensor_host::is_installed() {
                TempStatus::Waiting
            } else {
                TempStatus::SensorOff
            },
        }
    }
}

impl Default for CpuTempSource {
    fn default() -> Self {
        Self::new()
    }
}

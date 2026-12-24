//! CPU temperature and package power need administrator rights. Only this small part has them.
//!
//! `PulseBarSensor.exe` (a copy of the program in `Program Files`, where normal programs cannot
//! change it) runs as a system task and publishes six numbers in read-only shared memory.
//! The visible app runs with normal rights and reads them. The only thing the app can send back
//! is "someone is watching", so there is no command channel to abuse.

use crate::autostart;
use crate::sensors::cpu_temp_pawnio::{CpuTempReading, PawnIoCpuTempProvider};
use crate::sensors::TempStatus;
use crate::storage::write_atomic;
use crate::winutil::{
    is_process_elevated, program_files_dir, run_elevated_and_wait, schtasks,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{fence, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_READ,
    FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READWRITE,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{
    CreateEventW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, INFINITE,
};

pub const HOST_ARG: &str = "--sensor-host";
pub const INSTALL_ARG: &str = "--install-sensor";
pub const REMOVE_ARG: &str = "--remove-sensor";
pub const TASK_NAME: &str = "PulseBar_Sensor";

const SHARED_NAME: PCWSTR = w!("Global\\PulseBar.Sensor.v1");
const WAKE_NAME: PCWSTR = w!("Global\\PulseBar.SensorWake.v1");
// System and administrators own both objects. Signed-in users may read the numbers / set the event.
const SHARED_SDDL: PCWSTR = w!("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GR;;;IU)S:(ML;;NW;;;ME)");
const WAKE_SDDL: PCWSTR = w!("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x100002;;;IU)S:(ML;;NW;;;ME)");
const MAGIC: u32 = 0x5042_5331; // "PBS1"
const SAMPLE_EVERY: Duration = Duration::from_millis(1000);
const IDLE_AFTER: Duration = Duration::from_secs(8);
const STALE_AFTER_MS: u64 = 4_000;

/// One reading behind a sequence counter: odd while being written, even when complete.
#[repr(C)]
struct Shared {
    magic: AtomicU32,
    seq: AtomicU32,
    tick_ms: AtomicU64,
    status: AtomicU32,
    temp: AtomicU32,
    max_core: AtomicU32,
    package_w: AtomicU32,
    dram_w: AtomicU32,
}

fn status_code(s: TempStatus) -> u32 {
    match s {
        TempStatus::Ok => 1,
        TempStatus::MissingPawnio => 2,
        TempStatus::Unsupported => 3,
        _ => 0,
    }
}

impl Shared {
    fn publish(&self, r: &CpuTempReading, tick_ms: u64) {
        let bits = |v: Option<f32>| v.unwrap_or(f32::NAN).to_bits();
        let seq = self.seq.load(Ordering::Relaxed);
        self.seq.store(seq.wrapping_add(1) | 1, Ordering::Relaxed);
        fence(Ordering::Release);
        self.tick_ms.store(tick_ms, Ordering::Relaxed);
        self.status.store(status_code(r.status), Ordering::Relaxed);
        self.temp.store(bits(r.package_temp_c), Ordering::Relaxed);
        self.max_core.store(bits(r.max_core_temp_c), Ordering::Relaxed);
        self.package_w.store(bits(r.package_power_w), Ordering::Relaxed);
        self.dram_w.store(bits(r.dram_power_w), Ordering::Relaxed);
        self.magic.store(MAGIC, Ordering::Relaxed);
        self.seq.store((seq | 1).wrapping_add(1), Ordering::Release);
    }

    fn read(&self, now_ms: u64) -> Option<CpuTempReading> {
        for _ in 0..8 {
            let before = self.seq.load(Ordering::Acquire);
            if before & 1 == 1 {
                std::hint::spin_loop();
                continue;
            }
            let magic = self.magic.load(Ordering::Relaxed);
            let tick = self.tick_ms.load(Ordering::Relaxed);
            let status = self.status.load(Ordering::Relaxed);
            let raw = [&self.temp, &self.max_core, &self.package_w, &self.dram_w]
                .map(|v| f32::from_bits(v.load(Ordering::Relaxed)));
            fence(Ordering::Acquire);
            if self.seq.load(Ordering::Relaxed) != before {
                continue;
            }
            if magic != MAGIC || now_ms.saturating_sub(tick) > STALE_AFTER_MS {
                return None;
            }
            let within = |v: f32, max: f32| (v.is_finite() && (0.0..=max).contains(&v)).then_some(v);
            return Some(CpuTempReading {
                package_temp_c: within(raw[0], 130.0),
                max_core_temp_c: within(raw[1], 130.0),
                package_power_w: within(raw[2], 500.0),
                dram_power_w: within(raw[3], 500.0),
                status: match status {
                    1 => TempStatus::Ok,
                    2 => TempStatus::MissingPawnio,
                    3 => TempStatus::Unsupported,
                    _ => return None,
                },
            });
        }
        None
    }
}

struct View {
    mapping: HANDLE,
    address: MEMORY_MAPPED_VIEW_ADDRESS,
}

// The mapped page only holds atomics and stays valid until the view is dropped.
unsafe impl Send for View {}

impl View {
    fn shared(&self) -> &Shared {
        unsafe { &*(self.address.Value as *const Shared) }
    }
}

impl Drop for View {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(self.address);
            let _ = CloseHandle(self.mapping);
        }
    }
}

fn attributes(sddl: PCWSTR) -> Option<SECURITY_ATTRIBUTES> {
    let mut sd = PSECURITY_DESCRIPTOR::default();
    unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl, 1, &mut sd, None).ok()? };
    // The descriptor lives as long as the process, which is as long as the objects do.
    Some(SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.0,
        bInheritHandle: false.into(),
    })
}

fn create_shared(name: PCWSTR, sddl: PCWSTR) -> Option<View> {
    let size = std::mem::size_of::<Shared>();
    let sa = attributes(sddl)?;
    unsafe {
        let mapping =
            CreateFileMappingW(INVALID_HANDLE_VALUE, Some(&sa), PAGE_READWRITE, 0, size as u32, name)
                .ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(mapping);
            return None;
        }
        let address = MapViewOfFile(mapping, FILE_MAP_WRITE | FILE_MAP_READ, 0, 0, size);
        if address.Value.is_null() {
            let _ = CloseHandle(mapping);
            return None;
        }
        Some(View { mapping, address })
    }
}

fn open_shared(name: PCWSTR) -> Option<View> {
    unsafe {
        let mapping = OpenFileMappingW(FILE_MAP_READ.0, false, name).ok()?;
        let address = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, std::mem::size_of::<Shared>());
        if address.Value.is_null() {
            let _ = CloseHandle(mapping);
            return None;
        }
        Some(View { mapping, address })
    }
}

/// Body of the elevated process. It sleeps completely while no PulseBar window is reading.
pub fn run_host() -> i32 {
    if !is_process_elevated() {
        return 5;
    }
    let Some(view) = create_shared(SHARED_NAME, SHARED_SDDL) else {
        return 1;
    };
    let Some(sa) = attributes(WAKE_SDDL) else { return 1 };
    let Ok(wake) = (unsafe { CreateEventW(Some(&sa), false, false, WAKE_NAME) }) else {
        return 1;
    };
    let mut provider = PawnIoCpuTempProvider::new();
    loop {
        unsafe { WaitForSingleObject(wake, INFINITE) };
        // Energy counters are differences: throw away the one that spans the sleep.
        provider.sample();
        let mut last_request = Instant::now();
        while last_request.elapsed() < IDLE_AFTER {
            if unsafe { WaitForSingleObject(wake, 0) } == WAIT_OBJECT_0 {
                last_request = Instant::now();
            }
            std::thread::sleep(SAMPLE_EVERY);
            let reading = provider.sample();
            view.shared().publish(&reading, unsafe { GetTickCount64() });
            if reading.status != TempStatus::Ok {
                // PawnIO may have been installed in the meantime.
                std::thread::sleep(Duration::from_secs(1));
                provider.reinitialize();
            }
        }
    }
}

/// Reading side, used by the app.
#[derive(Default)]
pub struct SensorClient {
    view: Option<View>,
    wake: Option<isize>,
}

impl SensorClient {
    pub fn sample(&mut self) -> Option<CpuTempReading> {
        if self.view.is_none() {
            self.view = open_shared(SHARED_NAME);
        }
        if self.wake.is_none() {
            self.wake = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, WAKE_NAME) }
                .ok()
                .map(|h| h.0 as isize);
        }
        if let Some(raw) = self.wake {
            unsafe {
                let _ = SetEvent(HANDLE(raw as *mut _));
            }
        }
        let reading = self.view.as_ref()?.shared().read(unsafe { GetTickCount64() });
        if reading.is_none() {
            // The host may have been replaced: let go of its old objects and look again next time.
            self.close();
        }
        reading
    }

    fn close(&mut self) {
        self.view = None;
        if let Some(raw) = self.wake.take() {
            unsafe {
                let _ = CloseHandle(HANDLE(raw as *mut _));
            }
        }
    }
}

impl Drop for SensorClient {
    fn drop(&mut self) {
        self.close();
    }
}

fn install_dir() -> PathBuf {
    program_files_dir().join("PulseBar")
}

fn host_exe() -> PathBuf {
    install_dir().join("PulseBarSensor.exe")
}

pub fn is_installed() -> bool {
    host_exe().is_file()
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Unlike the defaults of `schtasks`, this also starts on battery and has no 72 hour limit.
/// The logon trigger covers "fast startup", where Windows does not count as freshly booted.
pub fn task_xml(exe: &Path) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Reads CPU temperature and power for PulseBar.</Description>
  </RegistrationInfo>
  <Triggers>
    <BootTrigger><Enabled>true</Enabled></BootTrigger>
    <LogonTrigger><Enabled>true</Enabled></LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>S-1-5-18</UserId>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>7</Priority>
    <RestartOnFailure><Interval>PT1M</Interval><Count>3</Count></RestartOnFailure>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>"{}"</Command>
      <Arguments>{HOST_ARG}</Arguments>
    </Exec>
  </Actions>
</Task>
"#,
        xml_escape(&exe.to_string_lossy())
    )
}

fn retry<T>(mut f: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    let mut last = f();
    for _ in 0..12 {
        if last.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
        last = f();
    }
    last
}

/// Must run elevated.
pub fn install_elevated() -> Result<(), String> {
    let source = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = install_dir();
    let target = host_exe();
    std::fs::create_dir_all(&dir).map_err(|e| format!("Không tạo được {}: {e}", dir.display()))?;
    let _ = schtasks(&["/End", "/TN", TASK_NAME]);
    retry(|| std::fs::copy(&source, &target))
        .map_err(|e| format!("Không chép được bộ đọc cảm biến: {e}"))?;

    // Written inside Program Files: in %TEMP% another program could swap it before it is used.
    let xml_path = dir.join("task.xml");
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(task_xml(&target).encode_utf16().flat_map(u16::to_le_bytes));
    write_atomic(&xml_path, &bytes)?;
    let created =
        schtasks(&["/Create", "/TN", TASK_NAME, "/XML", &xml_path.to_string_lossy(), "/F"]);
    let _ = std::fs::remove_file(&xml_path);
    match created {
        Ok(out) if out.status.success() => {}
        Ok(out) => {
            return Err(format!(
                "Windows từ chối tác vụ đọc cảm biến: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ))
        }
        Err(e) => return Err(format!("Không chạy được schtasks: {e}")),
    }
    let _ = schtasks(&["/Run", "/TN", TASK_NAME]);
    Ok(())
}

/// Must run elevated.
fn remove_elevated() -> Result<(), String> {
    let _ = schtasks(&["/End", "/TN", TASK_NAME]);
    let _ = schtasks(&["/Delete", "/TN", TASK_NAME, "/F"]);
    if is_installed() {
        retry(|| std::fs::remove_file(host_exe()))
            .map_err(|e| format!("Không xoá được bộ đọc cảm biến: {e}"))?;
    }
    let _ = std::fs::remove_dir(install_dir());
    Ok(())
}

/// Called from the app. Shows one UAC prompt unless the app is already elevated.
pub fn install(exe: &Path) -> Result<(), String> {
    let had_legacy = autostart::legacy_task_points_to(exe);
    if is_process_elevated() {
        install_elevated()?;
        if had_legacy {
            autostart::enable(exe)?;
            autostart::delete_legacy_task()?;
        }
        return Ok(());
    }
    if had_legacy {
        // The elevated step below removes the old task, so its replacement has to be there first.
        autostart::enable(exe)?;
    }
    match run_elevated_and_wait(exe, INSTALL_ARG, 60_000)? {
        0 => Ok(()),
        _ => Err("Không cài được bộ đọc cảm biến. Hãy thử lại.".to_string()),
    }
}

pub fn remove(exe: &Path) -> Result<(), String> {
    if is_process_elevated() {
        return remove_elevated();
    }
    match run_elevated_and_wait(exe, REMOVE_ARG, 60_000)? {
        0 => Ok(()),
        _ => Err("Không gỡ được bộ đọc cảm biến. Hãy thử lại.".to_string()),
    }
}

/// Handles the helper command lines. `None` means: start the normal app.
pub fn dispatch(arg: Option<&str>) -> Option<i32> {
    let code = |r: Result<(), String>| if r.is_ok() { 0 } else { 1 };
    match arg? {
        HOST_ARG => Some(run_host()),
        INSTALL_ARG => Some(code(install_elevated().and_then(|_| {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            if autostart::legacy_task_points_to(&exe) {
                autostart::delete_legacy_task()?;
            }
            Ok(())
        }))),
        REMOVE_ARG => Some(code(remove_elevated())),
        autostart::REMOVE_LEGACY_ARG => Some(code(autostart::delete_legacy_task())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading() -> CpuTempReading {
        CpuTempReading {
            package_temp_c: Some(51.5),
            max_core_temp_c: Some(55.0),
            package_power_w: Some(38.25),
            dram_power_w: None,
            status: TempStatus::Ok,
        }
    }

    fn empty() -> Shared {
        // All-zero is what fresh shared memory looks like.
        unsafe { std::mem::zeroed() }
    }

    #[test]
    fn reading_survives_the_round_trip() {
        let s = empty();
        assert!(s.read(0).is_none(), "empty memory is not a reading");
        s.publish(&reading(), 10_000);
        let r = s.read(10_500).unwrap();
        assert_eq!(r.package_temp_c, Some(51.5));
        assert_eq!(r.package_power_w, Some(38.25));
        assert_eq!(r.dram_power_w, None);
        assert_eq!(r.status, TempStatus::Ok);
    }

    #[test]
    fn stale_half_written_or_absurd_values_are_rejected() {
        let s = empty();
        s.publish(&reading(), 10_000);
        assert!(s.read(10_000 + STALE_AFTER_MS + 1).is_none());
        s.publish(&CpuTempReading { package_temp_c: Some(9_999.0), ..reading() }, 20_000);
        assert_eq!(s.read(20_000).unwrap().package_temp_c, None);
        s.seq.fetch_add(1, Ordering::SeqCst);
        assert!(s.read(20_000).is_none());
    }

    #[test]
    fn shared_memory_works_between_two_handles_and_readers_cannot_write() {
        // `Local\` needs no special rights; the access rules are the real ones.
        let name = crate::winutil::to_wide(&format!("Local\\PulseBar.Test.{}", std::process::id()));
        let name = PCWSTR(name.as_ptr());
        let host = create_shared(name, SHARED_SDDL).expect("create");
        assert!(create_shared(name, SHARED_SDDL).is_none(), "a second host must not start");
        host.shared().publish(&reading(), 1_000);
        let client = open_shared(name).expect("open for reading");
        assert_eq!(client.shared().read(1_000).unwrap().package_temp_c, Some(51.5));
        if !is_process_elevated() {
            let denied = unsafe { OpenFileMappingW(FILE_MAP_WRITE.0, false, name) };
            assert!(denied.is_err(), "normal programs must not be able to write");
        }
    }

    #[test]
    fn task_has_no_battery_or_time_limit() {
        let xml = task_xml(Path::new(r"C:\Program Files\PulseBar\PulseBarSensor.exe"));
        assert!(xml.contains("<DisallowStartIfOnBatteries>false<"));
        assert!(xml.contains("<StopIfGoingOnBatteries>false<"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S<"));
        assert!(xml.contains("<Command>\"C:\\Program Files\\PulseBar\\PulseBarSensor.exe\"</Command>"));
    }

    #[test]
    fn unknown_arguments_start_the_normal_app() {
        assert_eq!(dispatch(None), None);
        assert_eq!(dispatch(Some("--updated")), None);
    }

    /// Run by scripts/test-elevated.ps1 after the reader has been installed.
    #[test]
    #[ignore = "needs an installed sensor host"]
    fn installed_host_answers() {
        let mut client = SensorClient::default();
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if let Some(reading) = client.sample() {
                println!("host answered: {reading:?}");
                return;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        panic!("the sensor host did not answer");
    }
}

//! Hardware observations and recoverable clock controls for the ClockCap CLI.

use std::ops::RangeInclusive;

#[cfg(all(windows, target_arch = "x86_64"))]
mod windows;

#[cfg(all(windows, target_arch = "x86_64"))]
pub mod cpu_policy;

#[cfg(all(windows, target_arch = "x86_64"))]
pub mod gpu_offset;

#[cfg(all(windows, target_arch = "x86_64"))]
pub use windows::gpu_curve::CurveStatus;

#[derive(Debug)]
pub struct Cpu {
    pub name: Option<String>,
    pub sampled_logical_processors: usize,
    pub reported_mhz: RangeInclusive<u32>,
    pub max_turbo_mhz: Option<u32>,
    pub hottest_core_celsius: Option<i32>,
    pub package_temperature_celsius: Option<i32>,
}

#[derive(Debug)]
pub struct NvidiaGpu {
    pub name: String,
    pub uuid: String,
    pub driver_version: String,
    pub core_mhz: Option<u32>,
    pub max_core_mhz: Option<u32>,
    pub memory_mhz: Option<u32>,
    pub temperature_celsius: Option<u32>,
}

#[derive(Debug)]
pub struct ProbeReport {
    pub cpu: Result<Cpu, String>,
    pub windows_display_adapters: Vec<String>,
    pub nvidia_gpus: Result<Vec<NvidiaGpu>, String>,
}

/// Samples the independent CPU and GPU sources without changing any settings.
#[cfg(all(windows, target_arch = "x86_64"))]
pub fn probe() -> ProbeReport {
    ProbeReport {
        cpu: windows::cpu::probe(),
        windows_display_adapters: windows::display_adapter_names(),
        nvidia_gpus: windows::nvidia::probe(),
    }
}

/// Combined desktop snapshot: probe, CPU policy, and one GPU offset status.
#[cfg(all(windows, target_arch = "x86_64"))]
#[derive(Debug)]
pub struct DashboardReport {
    pub probe: ProbeReport,
    pub cpu: Result<cpu_policy::CpuStatus, String>,
    pub gpu_uuid: Option<String>,
    pub gpu: Option<Result<gpu_offset::GpuStatus, String>>,
    pub gpu_curve: Option<CurveStatus>,
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub fn dashboard(requested_gpu: Option<&str>) -> DashboardReport {
    let session = windows::nvidia::probe_session();
    let probe = ProbeReport {
        cpu: windows::cpu::probe(),
        windows_display_adapters: windows::display_adapter_names(),
        nvidia_gpus: session.1,
    };
    let cpu = cpu_policy::status();
    let gpu_uuid = requested_gpu
        .map(str::to_owned)
        .or_else(|| first_nvidia_uuid(&probe));
    let gpu = gpu_uuid.as_deref().map(|uuid| match &session.0 {
        Ok(nvml) => gpu_offset::status_on(nvml, uuid),
        Err(_) => gpu_offset::status(uuid),
    });
    let gpu_curve = gpu_uuid.as_deref().and_then(|uuid| {
        let device = session.0.as_ref().ok()?.device(uuid).ok()?;
        let driver = session.0.as_ref().ok()?.driver_version().ok()?;
        let verified = gpu_offset::verified_pair(&device.name().ok()?, &driver);
        Some(windows::gpu_curve::observe(&device, verified))
    });
    DashboardReport {
        probe,
        cpu,
        gpu_uuid,
        gpu,
        gpu_curve,
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn first_nvidia_uuid(probe: &ProbeReport) -> Option<String> {
    probe
        .nvidia_gpus
        .as_ref()
        .ok()?
        .iter()
        .map(|gpu| gpu.uuid.clone())
        .find(|uuid| gpu_offset::looks_like_uuid(uuid))
}

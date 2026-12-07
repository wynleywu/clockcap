//! Hardware observations and recoverable clock controls for the ClockCap CLI.

use std::ops::RangeInclusive;

#[cfg(all(windows, target_arch = "x86_64"))]
mod windows;

#[cfg(all(windows, target_arch = "x86_64"))]
pub mod cpu_policy;

#[cfg(all(windows, target_arch = "x86_64"))]
pub mod gpu_amd;

#[cfg(all(windows, target_arch = "x86_64"))]
pub mod gpu_offset;

#[cfg(all(windows, target_arch = "x86_64"))]
pub use windows::adlx::AmdGpu;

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
    #[cfg(all(windows, target_arch = "x86_64"))]
    pub amd_gpus: Result<Vec<AmdGpu>, String>,
}

/// Samples the independent CPU and GPU sources without changing any settings.
#[cfg(all(windows, target_arch = "x86_64"))]
pub fn probe() -> ProbeReport {
    ProbeReport {
        cpu: windows::cpu::probe(),
        windows_display_adapters: windows::display_adapter_names(),
        nvidia_gpus: windows::nvidia::probe(),
        amd_gpus: windows::adlx::probe(),
    }
}

/// Combined desktop snapshot: probe, CPU policy, and one GPU status.
#[cfg(all(windows, target_arch = "x86_64"))]
#[derive(Debug)]
pub struct DashboardReport {
    pub probe: ProbeReport,
    pub cpu: Result<cpu_policy::CpuStatus, String>,
    pub gpu_uuid: Option<String>,
    pub gpu: Option<Result<gpu_offset::GpuStatus, String>>,
    pub gpu_curve: Option<CurveStatus>,
    pub amd_gpu: Option<Result<gpu_amd::AmdGpuStatus, String>>,
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub fn dashboard(requested_gpu: Option<&str>) -> DashboardReport {
    let session = windows::nvidia::probe_session();
    let requested_amd = requested_gpu.filter(|id| gpu_amd::looks_like_amd_id(id));
    let (amd_gpus, amd_obs) = windows::adlx::probe_with_selected(requested_amd);
    let probe = ProbeReport {
        cpu: windows::cpu::probe(),
        windows_display_adapters: windows::display_adapter_names(),
        nvidia_gpus: session.1,
        amd_gpus,
    };
    let cpu = cpu_policy::status();
    let gpu_uuid = requested_gpu
        .map(str::to_owned)
        .or_else(|| first_nvidia_uuid(&probe))
        .or_else(|| first_amd_id(&probe));
    let is_amd = gpu_uuid.as_deref().is_some_and(gpu_amd::looks_like_amd_id);
    let (gpu, gpu_curve, amd_gpu) = if is_amd {
        let amd = gpu_uuid.as_deref().map(|id| match amd_obs {
            Some(obs) => gpu_amd::status_from_observation(id, obs),
            None => gpu_amd::status(id),
        });
        (None, None, amd)
    } else {
        let gpu = gpu_uuid.as_deref().map(|uuid| match &session.0 {
            Ok(nvml) => gpu_offset::status_on(nvml, uuid),
            Err(_) => gpu_offset::status(uuid),
        });
        let gpu_curve = gpu_uuid.as_deref().and_then(|uuid| {
            let device = session.0.as_ref().ok()?.device(uuid).ok()?;
            Some(windows::gpu_curve::observe(&device))
        });
        (gpu, gpu_curve, None)
    };
    DashboardReport {
        probe,
        cpu,
        gpu_uuid,
        gpu,
        gpu_curve,
        amd_gpu,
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

#[cfg(all(windows, target_arch = "x86_64"))]
fn first_amd_id(probe: &ProbeReport) -> Option<String> {
    probe
        .amd_gpus
        .as_ref()
        .ok()?
        .iter()
        .map(|gpu| gpu.id.clone())
        .find(|id| gpu_amd::looks_like_amd_id(id))
}

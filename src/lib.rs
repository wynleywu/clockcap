//! Hardware observations and recoverable clock controls for the ClockCap CLI.

use std::ops::RangeInclusive;

#[cfg(all(windows, target_arch = "x86_64"))]
mod windows;

#[cfg(all(windows, target_arch = "x86_64"))]
pub mod cpu_policy;

#[cfg(all(windows, target_arch = "x86_64"))]
pub mod gpu_offset;

#[derive(Debug)]
pub struct Cpu {
    pub name: Option<String>,
    pub sampled_logical_processors: usize,
    pub reported_mhz: RangeInclusive<u32>,
}

#[derive(Debug)]
pub struct NvidiaGpu {
    pub name: String,
    pub uuid: String,
    pub driver_version: String,
    pub core_mhz: Option<u32>,
    pub memory_mhz: Option<u32>,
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

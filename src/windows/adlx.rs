//! Dynamic AMD ADLX C-API bindings for read-only telemetry and manual graphics max-clock control.

use std::ffi::{CStr, c_char, c_void};
use std::mem::transmute;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;

use super::nvml::Library;

const HKEY_LOCAL_MACHINE: isize = 0x8000_0002u32 as isize;
const RRF_RT_REG_SZ: u32 = 0x0000_0002;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueW(
        hkey: isize,
        sub_key: *const u16,
        value: *const u16,
        flags: u32,
        pdw_type: *mut u32,
        pv_data: *mut c_void,
        pcb_data: *mut u32,
    ) -> i32;
}

const ADLX_OK: i32 = 0;
const ADLX_ALREADY_ENABLED: i32 = 1;
const ADLX_ALREADY_INITIALIZED: i32 = 2;
const ADLX_FALLBACK_VERSION: u64 = 1u64 << 48;

type AdlxQueryFullVersionFn = unsafe extern "C" fn(*mut u64) -> i32;
type AdlxInitializeFn = unsafe extern "C" fn(u64, *mut *mut IAdlxSystem) -> i32;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AdlxIntRange {
    pub min_value: i32,
    pub max_value: i32,
    pub step: i32,
}

#[repr(C)]
struct IAdlxInterfaceVtbl {
    acquire: unsafe extern "system" fn(*mut IAdlxInterface) -> i32,
    release: unsafe extern "system" fn(*mut IAdlxInterface) -> i32,
    query_interface:
        unsafe extern "system" fn(*mut IAdlxInterface, *const u16, *mut *mut c_void) -> i32,
}

#[repr(C)]
struct IAdlxInterface {
    vtbl: *const IAdlxInterfaceVtbl,
}

#[repr(C)]
struct IAdlxSystemVtbl {
    get_hybrid_graphics_type: *const c_void,
    get_gpus: unsafe extern "system" fn(*mut IAdlxSystem, *mut *mut IAdlxGpuList) -> i32,
    query_interface: *const c_void,
    get_displays_services: *const c_void,
    get_desktops_services: *const c_void,
    get_gpus_changed_handling: *const c_void,
    enable_log: *const c_void,
    get_3d_settings_services: *const c_void,
    get_gpu_tuning_services:
        unsafe extern "system" fn(*mut IAdlxSystem, *mut *mut IAdlxGpuTuningServices) -> i32,
    get_perf_monitoring_services: unsafe extern "system" fn(
        *mut IAdlxSystem,
        *mut *mut IAdlxPerformanceMonitoringServices,
    ) -> i32,
    total_system_ram: *const c_void,
    get_i2c: *const c_void,
}

#[repr(C)]
struct IAdlxSystem {
    vtbl: *const IAdlxSystemVtbl,
}

#[repr(C)]
struct IAdlxGpuListVtbl {
    acquire: unsafe extern "system" fn(*mut IAdlxGpuList) -> i32,
    release: unsafe extern "system" fn(*mut IAdlxGpuList) -> i32,
    query_interface: *const c_void,
    size: unsafe extern "system" fn(*mut IAdlxGpuList) -> u32,
    empty: *const c_void,
    begin: *const c_void,
    end: *const c_void,
    at: *const c_void,
    clear: *const c_void,
    remove_back: *const c_void,
    add_back: *const c_void,
    at_gpu_list: unsafe extern "system" fn(*mut IAdlxGpuList, u32, *mut *mut IAdlxGpu) -> i32,
    add_back_gpu_list: *const c_void,
}

#[repr(C)]
struct IAdlxGpuList {
    vtbl: *const IAdlxGpuListVtbl,
}

#[repr(C)]
struct IAdlxGpuVtbl {
    acquire: unsafe extern "system" fn(*mut IAdlxGpu) -> i32,
    release: unsafe extern "system" fn(*mut IAdlxGpu) -> i32,
    query_interface: *const c_void,
    vendor_id: *const c_void,
    asic_family_type: *const c_void,
    gpu_type: *const c_void,
    is_external: *const c_void,
    name: unsafe extern "system" fn(*mut IAdlxGpu, *mut *const c_char) -> i32,
    driver_path: unsafe extern "system" fn(*mut IAdlxGpu, *mut *const c_char) -> i32,
    pnp_string: *const c_void,
    has_desktops: *const c_void,
    total_vram: *const c_void,
    vram_type: *const c_void,
    bios_info: *const c_void,
    device_id: *const c_void,
    revision_id: *const c_void,
    subsystem_id: *const c_void,
    subsystem_vendor_id: *const c_void,
    unique_id: unsafe extern "system" fn(*mut IAdlxGpu, *mut i32) -> i32,
}

#[repr(C)]
struct IAdlxGpu {
    vtbl: *const IAdlxGpuVtbl,
}

#[repr(C)]
struct IAdlxGpuTuningServicesVtbl {
    acquire: unsafe extern "system" fn(*mut IAdlxGpuTuningServices) -> i32,
    release: unsafe extern "system" fn(*mut IAdlxGpuTuningServices) -> i32,
    query_interface: *const c_void,
    get_gpu_tuning_changed_handling: *const c_void,
    is_at_factory:
        unsafe extern "system" fn(*mut IAdlxGpuTuningServices, *mut IAdlxGpu, *mut u8) -> i32,
    reset_to_factory: unsafe extern "system" fn(*mut IAdlxGpuTuningServices, *mut IAdlxGpu) -> i32,
    is_supported_auto_tuning: *const c_void,
    is_supported_preset_tuning: *const c_void,
    is_supported_manual_gfx_tuning:
        unsafe extern "system" fn(*mut IAdlxGpuTuningServices, *mut IAdlxGpu, *mut u8) -> i32,
    is_supported_manual_vram_tuning: *const c_void,
    is_supported_manual_fan_tuning: *const c_void,
    is_supported_manual_power_tuning: *const c_void,
    get_auto_tuning: *const c_void,
    get_preset_tuning: *const c_void,
    get_manual_gfx_tuning: unsafe extern "system" fn(
        *mut IAdlxGpuTuningServices,
        *mut IAdlxGpu,
        *mut *mut IAdlxInterface,
    ) -> i32,
    get_manual_vram_tuning: *const c_void,
    get_manual_fan_tuning: *const c_void,
    get_manual_power_tuning: *const c_void,
}

#[repr(C)]
struct IAdlxGpuTuningServices {
    vtbl: *const IAdlxGpuTuningServicesVtbl,
}

#[repr(C)]
struct IAdlxManualGraphicsTuning2Vtbl {
    acquire: unsafe extern "system" fn(*mut IAdlxManualGraphicsTuning2) -> i32,
    release: unsafe extern "system" fn(*mut IAdlxManualGraphicsTuning2) -> i32,
    query_interface: *const c_void,
    get_gpu_min_frequency_range: *const c_void,
    get_gpu_min_frequency: *const c_void,
    set_gpu_min_frequency: *const c_void,
    get_gpu_max_frequency_range:
        unsafe extern "system" fn(*mut IAdlxManualGraphicsTuning2, *mut AdlxIntRange) -> i32,
    get_gpu_max_frequency:
        unsafe extern "system" fn(*mut IAdlxManualGraphicsTuning2, *mut i32) -> i32,
    set_gpu_max_frequency: unsafe extern "system" fn(*mut IAdlxManualGraphicsTuning2, i32) -> i32,
    get_gpu_voltage_range: *const c_void,
    get_gpu_voltage: *const c_void,
    set_gpu_voltage: *const c_void,
}

#[repr(C)]
struct IAdlxManualGraphicsTuning2 {
    vtbl: *const IAdlxManualGraphicsTuning2Vtbl,
}

#[repr(C)]
struct IAdlxPerformanceMonitoringServicesVtbl {
    acquire: unsafe extern "system" fn(*mut IAdlxPerformanceMonitoringServices) -> i32,
    release: unsafe extern "system" fn(*mut IAdlxPerformanceMonitoringServices) -> i32,
    query_interface: *const c_void,
    get_sampling_interval_range: *const c_void,
    set_sampling_interval: *const c_void,
    get_sampling_interval: *const c_void,
    get_max_perf_history_size_range: *const c_void,
    set_max_perf_history_size: *const c_void,
    get_max_perf_history_size: *const c_void,
    clear_perf_history: *const c_void,
    get_current_perf_history_size: *const c_void,
    start_perf_tracking: *const c_void,
    stop_perf_tracking: *const c_void,
    get_all_metrics_history: *const c_void,
    get_gpu_metrics_history: *const c_void,
    get_system_metrics_history: *const c_void,
    get_fps_history: *const c_void,
    get_current_all_metrics: *const c_void,
    get_current_gpu_metrics: unsafe extern "system" fn(
        *mut IAdlxPerformanceMonitoringServices,
        *mut IAdlxGpu,
        *mut *mut IAdlxGpuMetrics,
    ) -> i32,
    get_current_system_metrics: *const c_void,
    get_current_fps: *const c_void,
    get_supported_gpu_metrics: *const c_void,
    get_supported_system_metrics: *const c_void,
}

#[repr(C)]
struct IAdlxPerformanceMonitoringServices {
    vtbl: *const IAdlxPerformanceMonitoringServicesVtbl,
}

#[repr(C)]
struct IAdlxGpuMetricsVtbl {
    acquire: unsafe extern "system" fn(*mut IAdlxGpuMetrics) -> i32,
    release: unsafe extern "system" fn(*mut IAdlxGpuMetrics) -> i32,
    query_interface: *const c_void,
    timestamp: *const c_void,
    gpu_usage: *const c_void,
    gpu_clock_speed: unsafe extern "system" fn(*mut IAdlxGpuMetrics, *mut i32) -> i32,
    gpu_vram_clock_speed: unsafe extern "system" fn(*mut IAdlxGpuMetrics, *mut i32) -> i32,
    gpu_temperature: unsafe extern "system" fn(*mut IAdlxGpuMetrics, *mut f64) -> i32,
    gpu_hotspot_temperature: *const c_void,
    gpu_power: *const c_void,
    gpu_total_board_power: *const c_void,
    gpu_fan_speed: *const c_void,
    gpu_vram: *const c_void,
    gpu_voltage: *const c_void,
    gpu_intake_temperature: *const c_void,
}

#[repr(C)]
struct IAdlxGpuMetrics {
    vtbl: *const IAdlxGpuMetricsVtbl,
}

struct Owned<T>(*mut T);

impl<T> Drop for Owned<T> {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Every ADLX interface wrapped by Owned inherits IADLXInterface,
            // whose second vtable slot is Release.
            unsafe {
                let iface = self.0.cast::<IAdlxInterface>();
                ((*(*iface).vtbl).release)(iface);
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct AmdGpu {
    pub id: String,
    pub name: String,
    pub driver_version: String,
    pub core_mhz: Option<u32>,
    pub max_core_mhz: Option<u32>,
    pub memory_mhz: Option<u32>,
    pub temperature_celsius: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AmdClockSnapshot {
    pub current_max_mhz: i32,
    pub min_limit_mhz: i32,
    pub max_limit_mhz: i32,
    pub step_mhz: i32,
    pub is_at_factory: bool,
}

struct AdlxGlobal(*mut IAdlxSystem);

// SAFETY: ADLX system pointer is initialized once and stays valid for process lifetime.
unsafe impl Send for AdlxGlobal {}
unsafe impl Sync for AdlxGlobal {}

fn system() -> Result<*mut IAdlxSystem, String> {
    static ADLX: OnceLock<Result<AdlxGlobal, String>> = OnceLock::new();
    ADLX.get_or_init(init_adlx)
        .as_ref()
        .map(|global| global.0)
        .map_err(Clone::clone)
}

fn init_adlx() -> Result<AdlxGlobal, String> {
    let lib = Library::load("amdadlx64.dll")?;
    // SAFETY: Export names and C signatures match the official AMD ADLX SDK.
    let init: AdlxInitializeFn = unsafe { transmute(lib.symbol(c"ADLXInitialize")?) };
    let version = lib
        .symbol(c"ADLXQueryFullVersion")
        .ok()
        .and_then(|sym| {
            let query: AdlxQueryFullVersionFn = unsafe { transmute(sym) };
            let mut full = 0u64;
            (unsafe { query(&mut full) } == ADLX_OK && full > 0).then_some(full)
        })
        .unwrap_or(ADLX_FALLBACK_VERSION);
    let mut sys = null_mut();
    let status = unsafe { init(version, &mut sys) };
    if (status != ADLX_OK && status != ADLX_ALREADY_INITIALIZED) || sys.is_null() {
        return Err(format!("ADLXInitialize returned {status}"));
    }
    Ok(AdlxGlobal(sys))
}

fn format_amd_id(unique_id: i32) -> String {
    format!("AMD-{:08X}", unique_id as u32)
}

fn read_cstr(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    // SAFETY: ADLX returns a valid NUL-terminated string owned by the GPU object.
    unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

fn sanitize_label(text: &str) -> Option<String> {
    let cleaned: String = text
        .chars()
        .filter(|ch| !ch.is_control())
        .collect::<String>()
        .trim()
        .to_owned();
    (!cleaned.is_empty()).then_some(cleaned)
}

fn read_registry_driver_version(driver_path: &str) -> Option<String> {
    let subkey = driver_path
        .strip_prefix(r"HKEY_LOCAL_MACHINE\")
        .or_else(|| driver_path.strip_prefix(r"HKLM\"))
        .or_else(|| driver_path.starts_with(r"SYSTEM\").then_some(driver_path))
        .unwrap_or(driver_path);
    let subkey_wide: Vec<u16> = subkey.encode_utf16().chain([0]).collect();
    let value_wide: Vec<u16> = "DriverVersion".encode_utf16().chain([0]).collect();
    let mut buf = [0u16; 128];
    let mut bytes = (buf.len() * 2) as u32;
    // SAFETY: subkey_wide and value_wide are NUL-terminated UTF-16; buf has capacity `bytes`.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey_wide.as_ptr(),
            value_wide.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != 0 || bytes < 2 {
        return None;
    }
    let units = ((bytes as usize) / 2).min(buf.len());
    let len = buf[..units].iter().position(|&u| u == 0).unwrap_or(units);
    sanitize_label(&String::from_utf16_lossy(&buf[..len]))
}

fn read_driver_label(gpu: *mut IAdlxGpu) -> String {
    let mut raw = null();
    // SAFETY: gpu is a live IADLXGPU instance.
    let status = unsafe { ((*(*gpu).vtbl).driver_path)(gpu, &mut raw) };
    if status == ADLX_OK
        && let Some(path) = read_cstr(raw).and_then(|value| sanitize_label(&value))
    {
        if let Some(version) = read_registry_driver_version(&path) {
            return version;
        }
        return path;
    }
    "ADLX".into()
}

fn query_manual_gfx2(
    tuning: *mut IAdlxGpuTuningServices,
    gpu: *mut IAdlxGpu,
) -> Result<Owned<IAdlxManualGraphicsTuning2>, String> {
    let mut supported = 0u8;
    // SAFETY: tuning and gpu are live ADLX interfaces.
    let status =
        unsafe { ((*(*tuning).vtbl).is_supported_manual_gfx_tuning)(tuning, gpu, &mut supported) };
    if status != ADLX_OK || supported == 0 {
        return Err("AMD GPU does not support manual graphics clock tuning".into());
    }
    let mut raw_iface = null_mut();
    let status = unsafe { ((*(*tuning).vtbl).get_manual_gfx_tuning)(tuning, gpu, &mut raw_iface) };
    if status != ADLX_OK || raw_iface.is_null() {
        return Err(format!("ADLX GetManualGFXTuning failed ({status})"));
    }
    let iface = Owned(raw_iface);
    let iid: Vec<u16> = "IADLXManualGraphicsTuning2"
        .encode_utf16()
        .chain([0])
        .collect();
    let mut gfx2: *mut c_void = null_mut();
    // SAFETY: iface is a live IADLXInterface; iid is NUL-terminated UTF-16.
    let status = unsafe { ((*(*iface.0).vtbl).query_interface)(iface.0, iid.as_ptr(), &mut gfx2) };
    if status != ADLX_OK || gfx2.is_null() {
        return Err("AMD GPU does not expose IADLXManualGraphicsTuning2".into());
    }
    Ok(Owned(gfx2.cast()))
}

fn gpu_list(sys: *mut IAdlxSystem) -> Result<Owned<IAdlxGpuList>, String> {
    let mut list = null_mut();
    // SAFETY: sys is a live IADLXSystem.
    let status = unsafe { ((*(*sys).vtbl).get_gpus)(sys, &mut list) };
    if status != ADLX_OK || list.is_null() {
        return Err(format!("ADLX GetGPUs failed ({status})"));
    }
    Ok(Owned(list))
}

fn tuning_services(sys: *mut IAdlxSystem) -> Result<Owned<IAdlxGpuTuningServices>, String> {
    let mut services = null_mut();
    let status = unsafe { ((*(*sys).vtbl).get_gpu_tuning_services)(sys, &mut services) };
    if status != ADLX_OK || services.is_null() {
        return Err(format!("ADLX GetGPUTuningServices failed ({status})"));
    }
    Ok(Owned(services))
}

fn perf_services(sys: *mut IAdlxSystem) -> Option<Owned<IAdlxPerformanceMonitoringServices>> {
    let mut services = null_mut();
    let status = unsafe { ((*(*sys).vtbl).get_perf_monitoring_services)(sys, &mut services) };
    (status == ADLX_OK && !services.is_null()).then_some(Owned(services))
}

pub(crate) fn probe() -> Result<Vec<AmdGpu>, String> {
    probe_with_selected(None).0
}

pub(crate) type AmdProbeResult = (
    Result<Vec<AmdGpu>, String>,
    Option<Result<crate::gpu_amd::AmdObservation, String>>,
);

pub(crate) fn probe_with_selected(selected_id: Option<&str>) -> AmdProbeResult {
    let sys = match system() {
        Ok(sys) => sys,
        Err(err) => {
            let obs = selected_id.map(|_| Err(err.clone()));
            return (Err(err), obs);
        }
    };
    let list = match gpu_list(sys) {
        Ok(list) => list,
        Err(err) => {
            let obs = selected_id.map(|_| Err(err.clone()));
            return (Err(err), obs);
        }
    };
    let perf = perf_services(sys);
    let tuning = tuning_services(sys);
    // SAFETY: list is a live IADLXGPUList.
    let count = unsafe { ((*(*list.0).vtbl).size)(list.0) };
    let mut result = Vec::new();
    let mut selected_obs: Option<Result<crate::gpu_amd::AmdObservation, String>> = None;
    for index in 0..count {
        let mut raw_gpu = null_mut();
        let status = unsafe { ((*(*list.0).vtbl).at_gpu_list)(list.0, index, &mut raw_gpu) };
        if status != ADLX_OK || raw_gpu.is_null() {
            continue;
        }
        let gpu = Owned(raw_gpu);
        let mut unique_id = 0i32;
        if unsafe { ((*(*gpu.0).vtbl).unique_id)(gpu.0, &mut unique_id) } != ADLX_OK {
            continue;
        }
        let id = format_amd_id(unique_id);
        let mut raw_name = null();
        let name = if unsafe { ((*(*gpu.0).vtbl).name)(gpu.0, &mut raw_name) } == ADLX_OK {
            read_cstr(raw_name)
                .and_then(|value| sanitize_label(&value))
                .unwrap_or_else(|| "AMD Radeon GPU".into())
        } else {
            "AMD Radeon GPU".into()
        };
        let driver_version = read_driver_label(gpu.0);
        let (core_mhz, memory_mhz, temperature_celsius) = perf
            .as_ref()
            .and_then(|svc| read_metrics(svc.0, gpu.0))
            .unwrap_or((None, None, None));
        let snap = match &tuning {
            Ok(svc) => read_clock_snapshot(svc.0, gpu.0),
            Err(err) => Err(err.clone()),
        };
        let max_core_mhz = snap
            .as_ref()
            .ok()
            .and_then(|s| (s.current_max_mhz > 0).then_some(s.current_max_mhz as u32));
        if selected_id.is_some_and(|want| want.eq_ignore_ascii_case(&id))
            || (selected_id.is_none() && selected_obs.is_none())
        {
            let can_write_clock = snap
                .as_ref()
                .is_ok_and(|s| s.min_limit_mhz > 0 && s.max_limit_mhz > s.min_limit_mhz);
            selected_obs = Some(Ok(crate::gpu_amd::AmdObservation {
                model: name.clone(),
                driver: driver_version.clone(),
                can_write_clock,
                clock: snap,
            }));
        }
        result.push(AmdGpu {
            id,
            name,
            driver_version,
            core_mhz,
            max_core_mhz,
            memory_mhz,
            temperature_celsius,
        });
    }
    if let Some(want) = selected_id
        && selected_obs.is_none()
    {
        selected_obs = Some(Err(format!("AMD GPU {want} was not found via ADLX")));
    }
    (Ok(result), selected_obs)
}

fn read_clock_snapshot(
    tuning: *mut IAdlxGpuTuningServices,
    gpu: *mut IAdlxGpu,
) -> Result<AmdClockSnapshot, String> {
    let mut at_factory = 0u8;
    let status = unsafe { ((*(*tuning).vtbl).is_at_factory)(tuning, gpu, &mut at_factory) };
    if status != ADLX_OK {
        return Err(format!("ADLX IsAtFactory failed ({status})"));
    }
    let gfx2 = query_manual_gfx2(tuning, gpu)?;
    let mut range = AdlxIntRange::default();
    let status = unsafe { ((*(*gfx2.0).vtbl).get_gpu_max_frequency_range)(gfx2.0, &mut range) };
    if status != ADLX_OK || range.min_value <= 0 || range.max_value < range.min_value {
        return Err(format!("ADLX GetGPUMaxFrequencyRange failed ({status})"));
    }
    let mut current = 0i32;
    let status = unsafe { ((*(*gfx2.0).vtbl).get_gpu_max_frequency)(gfx2.0, &mut current) };
    if status != ADLX_OK || current <= 0 {
        return Err(format!("ADLX GetGPUMaxFrequency failed ({status})"));
    }
    Ok(AmdClockSnapshot {
        current_max_mhz: current,
        min_limit_mhz: range.min_value,
        max_limit_mhz: range.max_value,
        step_mhz: range.step.max(1),
        is_at_factory: at_factory != 0,
    })
}

fn read_metrics(
    perf: *mut IAdlxPerformanceMonitoringServices,
    gpu: *mut IAdlxGpu,
) -> Option<(Option<u32>, Option<u32>, Option<u32>)> {
    let mut raw_metrics = null_mut();
    let status = unsafe { ((*(*perf).vtbl).get_current_gpu_metrics)(perf, gpu, &mut raw_metrics) };
    if status != ADLX_OK || raw_metrics.is_null() {
        return None;
    }
    let metrics = Owned(raw_metrics);
    let mut core = 0i32;
    let core_mhz = (unsafe { ((*(*metrics.0).vtbl).gpu_clock_speed)(metrics.0, &mut core) }
        == ADLX_OK
        && core > 0)
        .then_some(core as u32);
    let mut mem = 0i32;
    let memory_mhz = (unsafe { ((*(*metrics.0).vtbl).gpu_vram_clock_speed)(metrics.0, &mut mem) }
        == ADLX_OK
        && mem > 0)
        .then_some(mem as u32);
    let mut temp = 0.0f64;
    let temperature_celsius =
        (unsafe { ((*(*metrics.0).vtbl).gpu_temperature)(metrics.0, &mut temp) } == ADLX_OK
            && temp.is_finite()
            && (0.0..=150.0).contains(&temp))
        .then_some(temp.round() as u32);
    Some((core_mhz, memory_mhz, temperature_celsius))
}

pub(crate) struct AdlxDevice {
    gpu: Owned<IAdlxGpu>,
    tuning: Owned<IAdlxGpuTuningServices>,
    pub model: String,
    pub driver: String,
}

impl AdlxDevice {
    pub(crate) fn open(target_id: &str) -> Result<Self, String> {
        let sys = system()?;
        let list = gpu_list(sys)?;
        let tuning = tuning_services(sys)?;
        let count = unsafe { ((*(*list.0).vtbl).size)(list.0) };
        for index in 0..count {
            let mut raw_gpu = null_mut();
            if unsafe { ((*(*list.0).vtbl).at_gpu_list)(list.0, index, &mut raw_gpu) } != ADLX_OK
                || raw_gpu.is_null()
            {
                continue;
            }
            let gpu = Owned(raw_gpu);
            let mut unique_id = 0i32;
            if unsafe { ((*(*gpu.0).vtbl).unique_id)(gpu.0, &mut unique_id) } != ADLX_OK {
                continue;
            }
            if !format_amd_id(unique_id).eq_ignore_ascii_case(target_id) {
                continue;
            }
            let mut raw_name = std::ptr::null();
            let model = if unsafe { ((*(*gpu.0).vtbl).name)(gpu.0, &mut raw_name) } == ADLX_OK {
                read_cstr(raw_name).unwrap_or_else(|| "AMD Radeon GPU".into())
            } else {
                "AMD Radeon GPU".into()
            };
            let driver = read_driver_label(gpu.0);
            return Ok(Self {
                gpu,
                tuning,
                model,
                driver,
            });
        }
        Err(format!("AMD GPU {target_id} was not found via ADLX"))
    }

    pub(crate) fn snapshot(&self) -> Result<AmdClockSnapshot, String> {
        read_clock_snapshot(self.tuning.0, self.gpu.0)
    }

    pub(crate) fn set_max_clock(&mut self, mhz: i32) -> Result<(), String> {
        let gfx2 = query_manual_gfx2(self.tuning.0, self.gpu.0)?;
        let status = unsafe { ((*(*gfx2.0).vtbl).set_gpu_max_frequency)(gfx2.0, mhz) };
        if status != ADLX_OK && status != ADLX_ALREADY_ENABLED {
            return Err(format!("ADLX SetGPUMaxFrequency({mhz}) failed ({status})"));
        }
        Ok(())
    }

    pub(crate) fn reset_to_factory(&mut self) -> Result<(), String> {
        let status =
            unsafe { ((*(*self.tuning.0).vtbl).reset_to_factory)(self.tuning.0, self.gpu.0) };
        if status != ADLX_OK && status != ADLX_ALREADY_ENABLED {
            return Err(format!("ADLX ResetToFactory failed ({status})"));
        }
        Ok(())
    }
}

//! Read-only voltage/frequency observations. The private NVAPI layout is
//! enabled only for the GPU/driver combination verified by ClockCap.
use std::ffi::{CStr, c_void};
use std::mem::{size_of, transmute};
use std::ptr::null_mut;
use std::sync::OnceLock;

use super::nvml::{Device, Library, PciInfo};

type Handle = *mut c_void;
type Query = unsafe extern "C" fn(u32) -> *const c_void;
type ReadGpu = unsafe extern "C" fn(Handle, *mut c_void) -> i32;

const MAX_GPUS: usize = 64;
const MAX_POINTS: usize = 256;
const MACM_HEADER_SIZE: usize = 36;
const MACM_CURVE: usize = 276;
const MACM_GPU_ID: std::ops::Range<usize> = 3500..3760;
const NVAPI_VF_INFO_BYTES: usize = 0x182c;
const NVAPI_VF_STATUS_BYTES: usize = 0x15b0c;
const NVAPI_VF_STATUS_START: usize = 0x68;
const NVAPI_VF_STATUS_STRIDE: usize = 348;
const VF_BIN_KHZ: u32 = 15_000;

#[derive(Debug, Default)]
pub struct CurveStatus {
    pub driver_mhz: Option<u32>,
    pub afterburner_mhz: Option<u32>,
    pub conflict: bool,
    pub error: Option<String>,
}

#[derive(Clone, Copy)]
struct Point {
    uv: u32,
    khz: u32,
    delta_khz: i32,
}

fn platform_mhz(points: &[Point]) -> Option<u32> {
    let end = points.last()?;
    let stable: Vec<_> = points
        .iter()
        .rev()
        .take_while(|point| point.khz == end.khz)
        .collect();
    (stable.len() >= 8
        && end.uv.saturating_sub(stable.last()?.uv) >= 50_000
        && end.khz >= 600_000
        && points.first()?.khz < end.khz)
        .then_some(end.khz / 1_000)
}

fn classify(
    driver: Result<Vec<Point>, String>,
    afterburner: Result<Vec<Point>, String>,
) -> CurveStatus {
    let driver_points = driver.as_deref().unwrap_or_default();
    let ab_points = afterburner.as_deref().unwrap_or_default();
    let driver_deltas = driver_points.iter().map(|point| point.delta_khz);
    let nonuniform = driver_deltas
        .clone()
        .min()
        .zip(driver_deltas.max())
        .is_some_and(|(low, high)| high.abs_diff(low) > VF_BIN_KHZ);
    CurveStatus {
        driver_mhz: platform_mhz(driver_points),
        afterburner_mhz: platform_mhz(ab_points),
        conflict: nonuniform || ab_points.iter().any(|point| point.delta_khz != 0),
        error: driver.err().or_else(|| afterburner.err()),
    }
}

pub(crate) fn observe(device: &Device<'_>, verified: bool) -> CurveStatus {
    let pci = match device.pci_info() {
        Ok(pci) if pci.domain == 0 && pci.function().is_some() => pci,
        _ => {
            return CurveStatus {
                error: Some("GPU PCI identity could not be confirmed".into()),
                ..Default::default()
            };
        }
    };
    let afterburner = read_afterburner(&pci);
    let driver = if verified {
        read_driver(&pci)
    } else {
        Err("GPU curve query is not verified for this device and driver".into())
    };
    classify(driver, afterburner)
}

/// Recheck under the caller's recovery lock at the point of a GPU mutation.
pub(crate) fn ensure_write_safe(device: &Device<'_>) -> Result<(), String> {
    let status = observe(device, true);
    if status.conflict {
        return Err("Custom GPU frequency curve detected; ClockCap left the GPU unchanged".into());
    }
    if let Some(error) = status.error {
        return Err(format!("GPU curve conflict check unavailable: {error}"));
    }
    Ok(())
}

fn word(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn valid_point(previous: Option<&Point>, uv: u32, khz: u32) -> bool {
    (300_000..=1_300_000).contains(&uv)
        && (100_000..=4_000_000).contains(&khz)
        && previous.is_none_or(|point| point.uv < uv)
}

fn read_driver(pci: &PciInfo) -> Result<Vec<Point>, String> {
    // Keep one system DLL reference and one initialization per process. Library
    // deliberately keeps driver modules loaded for the lifetime of the process.
    static NVAPI: OnceLock<Result<Query, String>> = OnceLock::new();
    let query = *NVAPI
        .get_or_init(init_nvapi)
        .as_ref()
        .map_err(Clone::clone)?;
    let symbol = |id| {
        // SAFETY: query is a live export taking an interface ID.
        let address = unsafe { query(id) };
        if address.is_null() {
            Err(format!("NVAPI read interface {id:#x} is unavailable"))
        } else {
            Ok(address)
        }
    };
    // SAFETY: These interface IDs and their signatures are defined by NVAPI.
    let enumerate: unsafe extern "C" fn(*mut Handle, *mut u32) -> i32 =
        unsafe { transmute(symbol(0xe5ac_921f)?) };
    let bus: ReadGpu = unsafe { transmute(symbol(0x1be0_b8e5)?) };
    let slot: ReadGpu = unsafe { transmute(symbol(0x2a0a_350f)?) };
    // SAFETY: Buffers and handles match the verified function signatures.
    let checked = |status| {
        if status == 0 {
            Ok(())
        } else {
            Err(format!("NVAPI curve query returned {status}"))
        }
    };
    let mut handles = [null_mut(); MAX_GPUS];
    let mut count = 0;
    unsafe { checked(enumerate(handles.as_mut_ptr(), &mut count))? };
    let mut matched = None;
    for &handle in handles
        .get(..count as usize)
        .ok_or("Invalid NVAPI GPU count")?
    {
        let mut bus_id = 0u32;
        let mut slot_id = 0u32;
        unsafe {
            checked(bus(handle, (&raw mut bus_id).cast()))?;
            checked(slot(handle, (&raw mut slot_id).cast()))?;
        }
        if bus_id == pci.bus && slot_id == pci.device && matched.replace(handle).is_some() {
            return Err("Ambiguous NVAPI GPU PCI location".into());
        }
    }
    let handle = matched.ok_or("No matching NVAPI GPU PCI location")?;
    if pci.function() != Some(0) {
        return Err("NVAPI curve cannot confirm PCI function".into());
    }
    let read_buffer = |id, version: u32, size, mask: &[u8]| -> Result<Vec<u8>, String> {
        // SAFETY: These two get-only interfaces use the specified versioned binary layouts.
        let read: ReadGpu = unsafe { transmute(symbol(id)?) };
        let mut result = vec![0; size];
        let header: u32 = (version << 16) | size as u32;
        result[..4].copy_from_slice(&header.to_le_bytes());
        result[4..4 + mask.len()].copy_from_slice(mask);
        unsafe { checked(read(handle, result.as_mut_ptr().cast()))? };
        Ok(result)
    };
    let info = read_buffer(0x507b_4b59, 1, NVAPI_VF_INFO_BYTES, &[])?;
    let mask = &info[4..36];
    let data = read_buffer(0x2153_7ad4, 3, NVAPI_VF_STATUS_BYTES, mask)?;
    let mut points = Vec::new();
    for (index, slot) in data[NVAPI_VF_STATUS_START..]
        .chunks_exact(NVAPI_VF_STATUS_STRIDE)
        .enumerate()
    {
        if mask[index / 8] & (1 << (index % 8)) == 0 {
            continue;
        }
        // The verified Ampere layout ends the graphics group at the first memory point.
        if word(slot, 0) != Some(0) {
            break;
        }
        let (khz, uv, base) = (
            word(slot, 4).unwrap(),
            word(slot, 8).unwrap(),
            word(slot, 12).unwrap(),
        );
        if !valid_point(points.last(), uv, khz) || !(100_000..=4_000_000).contains(&base) {
            return Err("Invalid NVAPI core curve points".into());
        }
        points.push(Point {
            uv,
            khz,
            delta_khz: khz as i32 - base as i32,
        });
    }
    if points.len() < 16 {
        return Err("Insufficient NVAPI core curve points".into());
    }
    Ok(points)
}

fn init_nvapi() -> Result<Query, String> {
    let lib = Library::load("nvapi64.dll")?;
    // SAFETY: These signatures match the system NVAPI export and initializer.
    let query: Query = unsafe { transmute(lib.symbol(c"nvapi_QueryInterface")?) };
    let address = unsafe { query(0x0150_e828) };
    if address.is_null() {
        return Err("NVAPI initialize interface is unavailable".into());
    }
    let init: unsafe extern "C" fn() -> i32 = unsafe { transmute(address) };
    let status = unsafe { init() };
    if status != 0 {
        return Err(format!("NVAPI initialization returned {status}"));
    }
    Ok(query)
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> Handle;
    fn MapViewOfFile(mapping: Handle, access: u32, high: u32, low: u32, len: usize) -> *const u8;
    fn UnmapViewOfFile(view: *const u8) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
    fn CreateToolhelp32Snapshot(flags: u32, process: u32) -> Handle;
    fn Process32FirstW(snapshot: Handle, entry: *mut ProcessEntry) -> i32;
    fn Process32NextW(snapshot: Handle, entry: *mut ProcessEntry) -> i32;
}

#[repr(C)]
struct ProcessEntry {
    size: u32,
    usage: u32,
    pid: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    name: [u16; 260],
}

fn afterburner_running() -> Result<bool, String> {
    // SAFETY: TH32CS_SNAPPROCESS snapshots process metadata without opening the processes.
    let snapshot = unsafe { CreateToolhelp32Snapshot(2, 0) };
    if snapshot as isize == -1 {
        return Err(format!(
            "Cannot check whether Afterburner is running: {}",
            std::io::Error::last_os_error()
        ));
    }
    let snapshot = Mapping(snapshot);
    // SAFETY: All-zero field values are valid for PROCESSENTRY32W before setting dwSize.
    let mut entry: ProcessEntry = unsafe { std::mem::zeroed() };
    entry.size = size_of::<ProcessEntry>() as u32;
    // SAFETY: entry has the native layout, required size, and a writable name buffer.
    let mut next = unsafe { Process32FirstW(snapshot.0, &mut entry) };
    while next != 0 {
        if super::utf16_field(&entry.name).eq_ignore_ascii_case("MSIAfterburner.exe") {
            return Ok(true);
        }
        next = unsafe { Process32NextW(snapshot.0, &mut entry) };
    }
    let error = std::io::Error::last_os_error();
    if error.raw_os_error() == Some(18) {
        Ok(false)
    } else {
        Err(format!("Cannot enumerate Afterburner process: {error}"))
    }
}

struct Mapping(Handle);

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: This object owns the native mapping handle.
        unsafe { CloseHandle(self.0) };
    }
}

impl Mapping {
    fn read(&self, len: usize) -> Result<Vec<u8>, String> {
        // SAFETY: The handle is live. Windows validates that len fits the read-only view.
        let view = unsafe { MapViewOfFile(self.0, 4, 0, 0, len) };
        if view.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        // The producer can update asynchronously. Copy twice using volatile reads and
        // reject a changing snapshot instead of interpreting a partially updated curve.
        let copy = || {
            (0..len)
                .map(|i| unsafe { view.add(i).read_volatile() })
                .collect::<Vec<_>>()
        };
        let first = copy();
        let stable = first == copy();
        // SAFETY: view is the exact live base address returned above.
        unsafe { UnmapViewOfFile(view) };
        if stable {
            Ok(first)
        } else {
            Err("Afterburner curve changed during read".into())
        }
    }
}

fn read_afterburner(pci: &PciInfo) -> Result<Vec<Point>, String> {
    let mut mapping = None;
    for name in ["MACMSharedMemory", r"Global\MACMSharedMemory"] {
        let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
        // SAFETY: The name is nul-terminated. FILE_MAP_READ grants only read access.
        let handle = unsafe { OpenFileMappingW(4, 0, wide.as_ptr()) };
        if !handle.is_null() {
            if mapping.replace(Mapping(handle)).is_some() {
                return Err("Multiple Afterburner control mappings are visible".into());
            }
        } else {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() != Some(2) {
                return Err(format!("Cannot read Afterburner control state: {error}"));
            }
        }
    }
    let Some(mapping) = mapping else {
        return if afterburner_running()? {
            Err("Afterburner is running but its GPU control state is unavailable".into())
        } else {
            Ok(Vec::new())
        };
    };
    let header = mapping.read(MACM_HEADER_SIZE)?;
    let header_len = word(&header, 8).unwrap() as usize;
    let count = word(&header, 12).unwrap() as usize;
    let stride = word(&header, 16).unwrap() as usize;
    if word(&header, 0) != Some(0x4d41_434d)
        || word(&header, 4) != Some(0x0002_0003)
        || !(MACM_HEADER_SIZE..=4096).contains(&header_len)
        || count > MAX_GPUS
        || !(MACM_GPU_ID.end..=8192).contains(&stride)
    {
        return Err("Unsupported Afterburner control state layout".into());
    }
    let data = mapping.read(header_len + count * stride)?;
    if data[..MACM_HEADER_SIZE] != header {
        return Err("Afterburner control state changed during read".into());
    }
    decode_afterburner(&data[header_len..], stride, pci)
}

fn decode_afterburner(bytes: &[u8], stride: usize, pci: &PciInfo) -> Result<Vec<Point>, String> {
    let function = pci.function().ok_or("Missing PCI function")?;
    let prefix = format!(
        "VEN_{:04X}&DEV_{:04X}&SUBSYS_{:08X}&REV_",
        pci.device_vendor & 0xffff,
        pci.device_vendor >> 16,
        pci.subsystem
    );
    let suffix = format!("&BUS_{}&DEV_{}&FN_{}", pci.bus, pci.device, function);
    let mut selected = None;
    for entry in bytes.chunks_exact(stride) {
        let name = CStr::from_bytes_until_nul(&entry[MACM_GPU_ID])
            .ok()
            .and_then(|name| name.to_str().ok())
            .filter(|name| name.starts_with("VEN_"))
            .ok_or("Missing Afterburner GPU identity")?;
        if name.starts_with(&prefix) && name.ends_with(&suffix) && selected.replace(entry).is_some()
        {
            return Err("Ambiguous Afterburner GPU identity".into());
        }
    }
    let Some(entry) = selected else {
        return Err("Afterburner control state has no matching GPU identity".into());
    };
    let n = word(entry, MACM_CURVE + 8).unwrap() as usize;
    if word(entry, MACM_CURVE) != Some(0x0002_0000) || !(16..=MAX_POINTS).contains(&n) {
        return Err("Unsupported Afterburner curve layout".into());
    }
    let mut points = Vec::with_capacity(n);
    for row in entry[MACM_CURVE + 12..MACM_CURVE + 12 + n * 12].chunks_exact(12) {
        let uv = word(row, 0).unwrap();
        let base = word(row, 4).unwrap();
        let delta_khz = word(row, 8).unwrap() as i32;
        let khz = base
            .checked_add_signed(delta_khz)
            .ok_or("Invalid Afterburner curve frequency")?;
        if !valid_point(points.last(), uv, khz) || delta_khz.unsigned_abs() > 1_000_000 {
            return Err("Invalid Afterburner curve points".into());
        }
        points.push(Point { uv, khz, delta_khz });
    }
    Ok(points)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn curve(mhz: u32, delta: i32) -> Vec<Point> {
        let mut points = vec![Point {
            uv: 800_000,
            khz: 1_600_000,
            delta_khz: 0,
        }];
        points.extend((0..12).map(|i| Point {
            uv: 1_000_000 + i * 6_250,
            khz: mhz * 1000,
            delta_khz: delta,
        }));
        points
    }

    #[test]
    fn custom_curve_blocks_even_if_platforms_agree_or_driver_read_fails() {
        let matching = classify(Ok(curve(1830, 0)), Ok(curve(1830, -150_000)));
        assert!(matching.conflict);
        assert_eq!(matching.afterburner_mhz, Some(1830));
        let unknown = classify(Err("read failure".into()), Ok(curve(1830, -150_000)));
        assert!(unknown.conflict && unknown.error.is_some());
    }

    #[test]
    fn default_curve_and_uniform_driver_offset_do_not_imply_conflict() {
        let mut driver = curve(1980, 0);
        driver
            .iter_mut()
            .for_each(|point| point.delta_khz = -100_000);
        let status = classify(Ok(driver), Ok(Vec::new()));
        assert!(!status.conflict && status.error.is_none());
        assert_eq!(status.driver_mhz, Some(1980));
    }

    #[test]
    fn ascending_curve_has_no_platform() {
        let mut points = curve(1980, 0);
        for (index, point) in points.iter_mut().enumerate() {
            point.khz += index as u32 * 15_000;
        }
        assert_eq!(platform_mhz(&points), None);
    }
}

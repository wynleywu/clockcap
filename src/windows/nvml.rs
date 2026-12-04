use std::ffi::{CStr, CString, c_char, c_void};
use std::mem::{size_of, transmute};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::null_mut;

type Handle = *mut c_void;
type Init = unsafe extern "C" fn() -> i32;
type DriverVersion = unsafe extern "C" fn(*mut c_char, u32) -> i32;
type DeviceCount = unsafe extern "C" fn(*mut u32) -> i32;
type DeviceByIndex = unsafe extern "C" fn(u32, *mut Handle) -> i32;
type DeviceByUuid = unsafe extern "C" fn(*const c_char, *mut Handle) -> i32;
type DeviceName = unsafe extern "C" fn(Handle, *mut c_char, u32) -> i32;
type ClockInfo = unsafe extern "C" fn(Handle, u32, *mut u32) -> i32;
type ReadPciInfo = unsafe extern "C" fn(Handle, *mut PciInfo) -> i32;
type ClockOffsets = unsafe extern "C" fn(Handle, *mut ClockOffset) -> i32;
type ErrorString = unsafe extern "C" fn(i32) -> *const c_char;

const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;
pub(crate) const PSTATE_COUNT: usize = 16;
const WRITE_PSTATE: u32 = 2;
pub(crate) const CLOCK_GRAPHICS: u32 = 0;
pub(crate) const CLOCK_MEM: u32 = 2;
const NVML_ERROR_NOT_SUPPORTED: i32 = 3;
const NVML_ERROR_NOT_FOUND: i32 = 6;

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct ClockOffset {
    version: u32,
    domain: u32,
    pstate: u32,
    pub(crate) value: i32,
    pub(crate) min: i32,
    pub(crate) max: i32,
}

impl ClockOffset {
    const fn graphics(pstate: u32, value: i32) -> Self {
        Self {
            version: (1 << 24) | size_of::<Self>() as u32,
            domain: 0,
            pstate,
            value,
            min: 0,
            max: 0,
        }
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(path: *const u16, file: Handle, flags: u32) -> Handle;
    fn GetProcAddress(module: Handle, symbol: *const c_char) -> *const c_void;
}

pub(super) struct Library(Handle);

impl Library {
    pub(super) fn load(name: &str) -> Result<Self, String> {
        let path = super::nvidia::system_directory()?.join(name);
        Self::load_absolute(&path)
    }

    pub(super) fn load_absolute(path: &Path) -> Result<Self, String> {
        let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: The full path is a live, nul-terminated UTF-16 buffer. Dependencies
        // are resolved from the Windows system directory.
        let handle =
            unsafe { LoadLibraryExW(wide.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if handle.is_null() {
            return Err(format!(
                "Could not load {}: {}",
                path.display(),
                std::io::Error::last_os_error()
            ));
        }
        Ok(Self(handle))
    }

    pub(super) fn symbol(&self, name: &CStr) -> Result<*const c_void, String> {
        // SAFETY: The module reference remains live and the symbol name is nul-terminated.
        let address = unsafe { GetProcAddress(self.0, name.as_ptr()) };
        if address.is_null() {
            return Err(format!(
                "Missing system driver export {}",
                name.to_string_lossy()
            ));
        }
        Ok(address)
    }
}

#[repr(C)]
#[derive(Default)]
pub(super) struct PciInfo {
    legacy_id: [u8; 16],
    pub domain: u32,
    pub bus: u32,
    pub device: u32,
    pub device_vendor: u32,
    pub subsystem: u32,
    bus_id: [u8; 32],
}

impl PciInfo {
    pub fn function(&self) -> Option<u32> {
        CStr::from_bytes_until_nul(&self.bus_id)
            .ok()?
            .to_str()
            .ok()?
            .rsplit_once('.')?
            .1
            .parse()
            .ok()
    }
}

pub(crate) struct Nvml {
    driver_version: DriverVersion,
    device_count: DeviceCount,
    device_by_index: DeviceByIndex,
    device_by_uuid: DeviceByUuid,
    device_name: DeviceName,
    device_uuid: DeviceName,
    clock_info: ClockInfo,
    max_clock_info: Option<ClockInfo>,
    temperature: Option<ClockInfo>,
    pci_info: Option<ReadPciInfo>,
    read_offsets: ClockOffsets,
    write_offsets: Option<ClockOffsets>,
    error_string: ErrorString,
}

impl Nvml {
    pub(crate) fn can_write_offsets(&self) -> bool {
        self.write_offsets.is_some()
    }

    pub(crate) fn open() -> Result<Self, String> {
        let library = Library::load("nvml.dll")?;
        // SAFETY: Each function type matches its named NVML C export. The functions
        // are stored with the module handle and will not escape its lifetime.
        unsafe {
            let init: Init = transmute(library.symbol(c"nvmlInit_v2")?);
            let driver_version: DriverVersion =
                transmute(library.symbol(c"nvmlSystemGetDriverVersion")?);
            let device_count: DeviceCount = transmute(library.symbol(c"nvmlDeviceGetCount_v2")?);
            let device_by_index: DeviceByIndex =
                transmute(library.symbol(c"nvmlDeviceGetHandleByIndex_v2")?);
            let device_by_uuid: DeviceByUuid =
                transmute(library.symbol(c"nvmlDeviceGetHandleByUUID")?);
            let device_name: DeviceName = transmute(library.symbol(c"nvmlDeviceGetName")?);
            let device_uuid: DeviceName = transmute(library.symbol(c"nvmlDeviceGetUUID")?);
            let clock_info: ClockInfo = transmute(library.symbol(c"nvmlDeviceGetClockInfo")?);
            let max_clock_info = library
                .symbol(c"nvmlDeviceGetMaxClockInfo")
                .ok()
                .map(|address| transmute::<*const c_void, ClockInfo>(address));
            let temperature = library
                .symbol(c"nvmlDeviceGetTemperature")
                .ok()
                .map(|address| transmute::<*const c_void, ClockInfo>(address));
            let read_offsets: ClockOffsets =
                transmute(library.symbol(c"nvmlDeviceGetClockOffsets")?);
            let write_offsets = library
                .symbol(c"nvmlDeviceSetClockOffsets")
                .ok()
                .map(|address| transmute::<*const c_void, ClockOffsets>(address));
            let error_string: ErrorString = transmute(library.symbol(c"nvmlErrorString")?);
            check(error_string, init(), "Initialize NVML")?;
            Ok(Self {
                driver_version,
                device_count,
                device_by_index,
                device_by_uuid,
                device_name,
                device_uuid,
                clock_info,
                max_clock_info,
                temperature,
                pci_info: library
                    .symbol(c"nvmlDeviceGetPciInfo_v3")
                    .ok()
                    .map(|address| transmute::<*const c_void, ReadPciInfo>(address)),
                read_offsets,
                write_offsets,
                error_string,
            })
        }
    }

    pub(crate) fn driver_version(&self) -> Result<String, String> {
        self.read_string("Read NVIDIA driver version", |buffer, len| {
            // SAFETY: read_string provides initialized, appropriately sized storage.
            unsafe { (self.driver_version)(buffer, len) }
        })
    }

    pub(crate) fn device_count(&self) -> Result<u32, String> {
        let mut count = 0;
        // SAFETY: count is a live u32 written by NVML.
        let status = unsafe { (self.device_count)(&mut count) };
        check(self.error_string, status, "Count NVIDIA GPUs")?;
        Ok(count)
    }

    pub(crate) fn device_by_index(&self, index: u32) -> Result<Device<'_>, String> {
        let mut handle = null_mut();
        // SAFETY: handle is a live output pointer for the duration of the call.
        let status = unsafe { (self.device_by_index)(index, &mut handle) };
        check(
            self.error_string,
            status,
            &format!("Open GPU at index {index}"),
        )?;
        self.wrap_handle(handle)
    }

    pub(crate) fn device(&self, uuid: &str) -> Result<Device<'_>, String> {
        let uuid = CString::new(uuid).map_err(|_| "GPU UUID contains a null byte")?;
        let mut handle = null_mut();
        // SAFETY: The UUID and output buffer remain live throughout the call.
        let status = unsafe { (self.device_by_uuid)(uuid.as_ptr(), &mut handle) };
        check(self.error_string, status, "Open GPU by UUID")?;
        self.wrap_handle(handle)
    }

    fn wrap_handle(&self, handle: Handle) -> Result<Device<'_>, String> {
        if handle.is_null() {
            return Err("NVML did not return a GPU handle".into());
        }
        Ok(Device { nvml: self, handle })
    }

    fn read_string(
        &self,
        operation: &str,
        read: impl FnOnce(*mut c_char, u32) -> i32,
    ) -> Result<String, String> {
        let mut bytes = [0u8; 128];
        let status = read(bytes.as_mut_ptr().cast(), bytes.len() as u32);
        check(self.error_string, status, operation)?;
        CStr::from_bytes_until_nul(&bytes)
            .map_err(|_| format!("{operation}: unterminated string"))?
            .to_str()
            .map(str::to_owned)
            .map_err(|_| format!("{operation}: invalid UTF-8"))
    }
}

pub(crate) struct Device<'a> {
    nvml: &'a Nvml,
    handle: Handle,
}

impl Device<'_> {
    pub(crate) fn temperature_celsius(&self) -> Option<u32> {
        const NVML_TEMPERATURE_GPU: u32 = 0;
        let read = self.nvml.temperature?;
        let mut celsius = 0;
        // SAFETY: The live device and writable Celsius output match the NVML signature.
        let status = unsafe { read(self.handle, NVML_TEMPERATURE_GPU, &mut celsius) };
        (status == 0 && celsius <= 150).then_some(celsius)
    }

    pub(crate) fn name(&self) -> Result<String, String> {
        self.nvml.read_string("Read GPU name", |buffer, len| {
            // SAFETY: The device is tied to the live NVML session and the buffer
            // is allocated with the provided byte length.
            unsafe { (self.nvml.device_name)(self.handle, buffer, len) }
        })
    }

    pub(crate) fn uuid(&self) -> Result<String, String> {
        self.nvml.read_string("Read GPU UUID", |buffer, len| {
            // SAFETY: The device is tied to the live NVML session and the buffer
            // is allocated with the provided byte length.
            unsafe { (self.nvml.device_uuid)(self.handle, buffer, len) }
        })
    }

    pub(crate) fn clock_mhz(&self, clock_type: u32) -> Result<Option<u32>, String> {
        let mut mhz = 0;
        // SAFETY: The device is live and mhz is a valid output u32.
        let status = unsafe { (self.nvml.clock_info)(self.handle, clock_type, &mut mhz) };
        if status == NVML_ERROR_NOT_SUPPORTED || status == NVML_ERROR_NOT_FOUND {
            return Ok(None);
        }
        check(self.nvml.error_string, status, "Read NVIDIA clock")?;
        Ok(Some(mhz))
    }

    pub(crate) fn max_clock_mhz(&self, clock_type: u32) -> Result<Option<u32>, String> {
        let Some(read) = self.nvml.max_clock_info else {
            return Ok(None);
        };
        let mut mhz = 0;
        // SAFETY: The device is live and mhz is a valid output u32.
        let status = unsafe { read(self.handle, clock_type, &mut mhz) };
        if status == NVML_ERROR_NOT_SUPPORTED || status == NVML_ERROR_NOT_FOUND {
            return Ok(None);
        }
        check(self.nvml.error_string, status, "Read NVIDIA max clock")?;
        Ok((mhz > 0).then_some(mhz))
    }

    pub(super) fn pci_info(&self) -> Result<PciInfo, String> {
        let read = self
            .nvml
            .pci_info
            .ok_or("NVML does not expose PCI device identity")?;
        let mut pci = PciInfo::default();
        // SAFETY: The device is live and pci uses the nvmlPciInfo_t v3 C layout.
        let status = unsafe { read(self.handle, &mut pci) };
        check(
            self.nvml.error_string,
            status,
            "Read NVIDIA PCI device identity",
        )?;
        Ok(pci)
    }

    pub(crate) fn offsets(&self) -> Result<[ClockOffset; PSTATE_COUNT], String> {
        let mut offsets = std::array::from_fn(|index| ClockOffset::graphics(index as u32, 0));
        for (index, entry) in offsets.iter_mut().enumerate() {
            // SAFETY: entry is the initialized v1 C struct and the device is live.
            let status = unsafe { (self.nvml.read_offsets)(self.handle, entry) };
            check(
                self.nvml.error_string,
                status,
                &format!("Read GRAPHICS offset for P{index}"),
            )?;
        }
        Ok(offsets)
    }

    pub(crate) fn set_offset(&mut self, value: i32) -> Result<(), String> {
        let write = self
            .nvml
            .write_offsets
            .ok_or("NVML does not export nvmlDeviceSetClockOffsets")?;
        let mut entry = ClockOffset::graphics(WRITE_PSTATE, value);
        // SAFETY: entry is the initialized v1 C struct and the device is live.
        let status = unsafe { write(self.handle, &mut entry) };
        check(self.nvml.error_string, status, "Write GRAPHICS offset")
    }
}

fn check(error_string: ErrorString, status: i32, operation: &str) -> Result<(), String> {
    if status == 0 {
        return Ok(());
    }
    // SAFETY: NVML supplies a static nul-terminated description for the error.
    let message = unsafe {
        let ptr = error_string(status);
        if ptr.is_null() {
            "Unknown NVML error".into()
        } else {
            CStr::from_ptr(ptr).to_string_lossy()
        }
    };
    let hint = if status == 4 {
        "; run apply or restore in an administrator terminal"
    } else {
        ""
    };
    Err(format!("{operation}: {message} ({status}){hint}"))
}

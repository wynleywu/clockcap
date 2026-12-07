//! Read only the Intel package temperature through the official PawnIO API.
use std::arch::x86_64::__cpuid;
use std::ffi::{OsString, c_char, c_void};
use std::fs::File;
use std::io::Read;
use std::mem::transmute;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;

use super::nvml::Library;
use super::shared_memory::{Handle, OwnedHandle};

const IA32_TEMPERATURE_TARGET: u64 = 0x1a2;
const IA32_PACKAGE_THERM_STATUS: u64 = 0x1b1;
const PKG_DIGITAL_READOUT_VALID: u64 = 1 << 31;
const INTEL_MSR_LEN: usize = 5452;
// IntelMSR.bin from the official PawnIO.Modules 0.2.12 release.
const INTEL_MSR_SHA256: [u8; 32] = [
    0x30, 0xa5, 0xa3, 0x02, 0x28, 0x3d, 0xe1, 0xe0, 0x80, 0xdf, 0xee, 0x99, 0xe6, 0x86, 0xec, 0xa9,
    0x1d, 0x7e, 0x53, 0xe9, 0x11, 0x09, 0x5c, 0xb9, 0x1a, 0x32, 0x0f, 0xb9, 0x61, 0xf1, 0xce, 0x12,
];

type Open = unsafe extern "system" fn(*mut Handle) -> i32;
type Load = unsafe extern "system" fn(Handle, *const u8, usize) -> i32;
type Execute = unsafe extern "system" fn(
    Handle,
    *const c_char,
    *const u64,
    usize,
    *mut u64,
    usize,
    *mut usize,
) -> i32;

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHGetFolderPathW(
        window: Handle,
        folder: i32,
        token: Handle,
        flags: u32,
        path: *mut u16,
    ) -> i32;
}

#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptHash(
        algorithm: Handle,
        secret: *const u8,
        secret_len: u32,
        input: *const u8,
        input_len: u32,
        output: *mut u8,
        output_len: u32,
    ) -> i32;
}

struct PawnIo {
    open: Open,
    load: Load,
    execute: Execute,
}

impl PawnIo {
    fn discover() -> Option<Self> {
        const CSIDL_PROGRAM_FILES: i32 = 0x26;
        let path = known_folder(CSIDL_PROGRAM_FILES)?;
        let dll = Library::load_absolute(&path.join("PawnIO").join("PawnIOLib.dll")).ok()?;
        // SAFETY: These types match the installed SDK's HRESULT exports. As with
        // the NVIDIA driver libraries, the DLL stays loaded for the process.
        Some(unsafe {
            Self {
                open: transmute::<*const c_void, Open>(dll.symbol(c"pawnio_open").ok()?),
                load: transmute::<*const c_void, Load>(dll.symbol(c"pawnio_load").ok()?),
                execute: transmute::<*const c_void, Execute>(dll.symbol(c"pawnio_execute").ok()?),
            }
        })
    }

    fn temperature(&self, module: &[u8]) -> Option<i32> {
        let mut handle = null_mut();
        // SAFETY: The output pointer and module buffer match the PawnIO API.
        if unsafe { (self.open)(&mut handle) } != 0 || handle.is_null() {
            return None;
        }
        let handle = OwnedHandle(handle);
        if unsafe { (self.load)(handle.0, module.as_ptr(), module.len()) } != 0 {
            return None;
        }
        let read_temperature_register = |register: u64| {
            let mut value = 0;
            let mut len = 0;
            // SAFETY: The official IntelMSR module read call takes one u64 and returns one u64.
            let result = unsafe {
                (self.execute)(
                    handle.0,
                    c"ioctl_read_msr".as_ptr(),
                    &register,
                    1,
                    &mut value,
                    1,
                    &mut len,
                )
            };
            (result == 0 && len == 1).then_some(value)
        };
        decode_temperature(
            read_temperature_register(IA32_TEMPERATURE_TARGET)?,
            read_temperature_register(IA32_PACKAGE_THERM_STATUS)?,
        )
    }
}

pub(super) fn package_temperature() -> Option<i32> {
    let vendor = __cpuid(0);
    if !supports_intel_package_thermal(
        vendor.eax,
        (vendor.ebx, vendor.edx, vendor.ecx),
        if vendor.eax >= 6 { __cpuid(6).eax } else { 0 },
    ) {
        return None;
    }
    const CSIDL_LOCAL_APPDATA: i32 = 0x1c;
    let module = known_folder(CSIDL_LOCAL_APPDATA)?
        .join("ClockCap")
        .join("IntelMSR.bin");
    let mut bytes = Vec::with_capacity(INTEL_MSR_LEN);
    File::open(module)
        .ok()?
        .take((INTEL_MSR_LEN + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    if !verified_module(&bytes) {
        return None;
    }
    static PAWN_IO: OnceLock<Option<PawnIo>> = OnceLock::new();
    PAWN_IO
        .get_or_init(PawnIo::discover)
        .as_ref()?
        .temperature(&bytes)
}

fn supports_intel_package_thermal(max_leaf: u32, vendor: (u32, u32, u32), leaf6_eax: u32) -> bool {
    const GENUINE_INTEL: (u32, u32, u32) = (0x756e_6547, 0x4965_6e69, 0x6c65_746e);
    max_leaf >= 6 && vendor == GENUINE_INTEL && (leaf6_eax & (1 << 6)) != 0
}

fn known_folder(id: i32) -> Option<PathBuf> {
    let mut folder = [0; 260];
    // SAFETY: The API writes a nul-terminated path into a MAX_PATH buffer.
    if unsafe { SHGetFolderPathW(null_mut(), id, null_mut(), 0, folder.as_mut_ptr()) } != 0 {
        return None;
    }
    let len = folder.iter().position(|&c| c == 0)?;
    let path = PathBuf::from(OsString::from_wide(&folder[..len]));
    path.is_absolute().then_some(path)
}

fn verified_module(bytes: &[u8]) -> bool {
    if bytes.len() != INTEL_MSR_LEN {
        return false;
    }
    const BCRYPT_SHA256_ALG_HANDLE: Handle = 0x41usize as Handle;
    let mut digest = [0; 32];
    // SAFETY: SHA-256 uses a 32-byte output, and neither input needs a key.
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            null(),
            0,
            bytes.as_ptr(),
            bytes.len() as u32,
            digest.as_mut_ptr(),
            digest.len() as u32,
        )
    };
    status == 0 && digest == INTEL_MSR_SHA256
}

fn decode_temperature(target: u64, package: u64) -> Option<i32> {
    if package & PKG_DIGITAL_READOUT_VALID == 0 {
        return None;
    }
    let tj_max = ((target >> 16) & 0xff) as i32;
    let below_tj_max = ((package >> 16) & 0x7f) as i32;
    let celsius = tj_max - below_tj_max;
    ((60..=125).contains(&tj_max) && (0..=125).contains(&celsius)).then_some(celsius)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_only_valid_package_samples() {
        let target = 100 << 16;
        let package = PKG_DIGITAL_READOUT_VALID | (57 << 16);
        assert_eq!(decode_temperature(target, package), Some(43));
        assert_eq!(decode_temperature(target, 57 << 16), None);
        assert_eq!(decode_temperature(0, package), None);
        assert_eq!(
            decode_temperature(target, PKG_DIGITAL_READOUT_VALID | (110 << 16)),
            None
        );
    }

    #[test]
    fn rejects_unapproved_module_bytes_even_with_the_expected_length() {
        assert!(!verified_module(&[0; INTEL_MSR_LEN]));
        assert!(!verified_module(&[]));
    }

    #[test]
    fn accepts_any_intel_cpu_advertising_package_thermal_management() {
        let intel = (0x756e_6547, 0x4965_6e69, 0x6c65_746e);
        let amd = (0x6874_7541, 0x6974_6e65, 0x444d_4163);
        assert!(supports_intel_package_thermal(0x16, intel, 1 << 6));
        assert!(!supports_intel_package_thermal(5, intel, 1 << 6));
        assert!(!supports_intel_package_thermal(0x16, intel, 0));
        assert!(!supports_intel_package_thermal(0x16, amd, 1 << 6));
    }
}

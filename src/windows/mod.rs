pub(super) mod adlx;
pub(super) mod cpu;
pub(super) mod gpu_curve;
pub(super) mod nvidia;
pub(super) mod nvml;
mod pawnio_temperature;
pub(super) mod power;
pub(super) mod recovery;
mod shared_memory;

use std::collections::HashSet;
use std::mem::size_of;
use std::ptr::null;

const DISPLAY_DEVICE_MIRRORING_DRIVER: u32 = 0x0000_0008;

#[repr(C)]
struct DisplayDevice {
    size: u32,
    name: [u16; 32],
    description: [u16; 128],
    state_flags: u32,
    device_id: [u16; 128],
    device_key: [u16; 128],
}

#[link(name = "user32")]
unsafe extern "system" {
    fn EnumDisplayDevicesW(
        device: *const u16,
        index: u32,
        display_device: *mut DisplayDevice,
        flags: u32,
    ) -> i32;
}

pub(super) fn display_adapter_names() -> Vec<String> {
    let mut adapters = Vec::new();
    let mut seen = HashSet::new();
    for index in 0..u32::MAX {
        let mut device = DisplayDevice {
            size: size_of::<DisplayDevice>() as u32,
            name: [0; 32],
            description: [0; 128],
            state_flags: 0,
            device_id: [0; 128],
            device_key: [0; 128],
        };
        // SAFETY: A null input selects adapters. The output uses the native
        // DISPLAY_DEVICEW layout and has its size initialized.
        if unsafe { EnumDisplayDevicesW(null(), index, &mut device, 0) } == 0 {
            break;
        }
        if device.state_flags & DISPLAY_DEVICE_MIRRORING_DRIVER != 0 {
            continue;
        }

        let name = utf16_field(&device.description);
        if !name.is_empty() && seen.insert(name.clone()) {
            adapters.push(name);
        }
    }
    adapters
}

fn utf16_field(field: &[u16]) -> String {
    let len = field
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(field.len());
    String::from_utf16_lossy(&field[..len]).trim().to_owned()
}

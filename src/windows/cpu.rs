use std::arch::x86_64::__cpuid;
use std::ffi::c_void;
use std::mem::size_of_val;
use std::ptr::null;

use crate::Cpu;

const PROCESSOR_INFORMATION: i32 = 11;
const ALL_PROCESSOR_GROUPS: u16 = 0xffff;

#[repr(C)]
#[derive(Clone, Default)]
struct ProcessorPowerInformation {
    number: u32,
    max_mhz: u32,
    current_mhz: u32,
    mhz_limit: u32,
    max_idle_state: u32,
    current_idle_state: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetActiveProcessorCount(group_number: u16) -> u32;
}

#[link(name = "powrprof")]
unsafe extern "system" {
    fn CallNtPowerInformation(
        level: i32,
        input: *const c_void,
        input_len: u32,
        output: *mut c_void,
        output_len: u32,
    ) -> i32;
}

pub(crate) fn probe() -> Result<Cpu, String> {
    // SAFETY: The sentinel value requests the count across Windows processor groups.
    let count = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
    if count == 0 {
        return Err("Windows did not report a logical processor count".into());
    }

    let mut processors = vec![ProcessorPowerInformation::default(); count as usize];
    let bytes = u32::try_from(size_of_val(processors.as_slice()))
        .map_err(|_| "Processor information exceeds the Windows buffer size")?;
    // SAFETY: This read-only information level requires no input. The buffer
    // has the native layout and the advertised capacity in bytes.
    let status = unsafe {
        CallNtPowerInformation(
            PROCESSOR_INFORMATION,
            null(),
            0,
            processors.as_mut_ptr().cast(),
            bytes,
        )
    };
    if status != 0 {
        return Err(format!(
            "CallNtPowerInformation returned 0x{:08X}",
            status as u32
        ));
    }

    let mut frequencies = processors
        .iter()
        .map(|processor| processor.current_mhz)
        .filter(|&mhz| mhz > 0);
    let first = frequencies
        .next()
        .ok_or("Windows did not report CPU frequencies")?;
    let (minimum, maximum, sampled_logical_processors) = frequencies
        .fold((first, first, 1), |(minimum, maximum, count), mhz| {
            (minimum.min(mhz), maximum.max(mhz), count + 1)
        });

    Ok(Cpu {
        name: processor_name(),
        sampled_logical_processors,
        reported_mhz: minimum..=maximum,
        max_turbo_mhz: max_turbo_mhz(maximum),
    })
}

fn max_turbo_mhz(base_mhz: u32) -> Option<u32> {
    if __cpuid(0).eax < 0x16 {
        return None;
    }
    let max_mhz = __cpuid(0x16).ebx & 0xFFFF;
    valid_turbo_mhz(max_mhz, base_mhz)
}

fn valid_turbo_mhz(candidate: u32, base_mhz: u32) -> Option<u32> {
    (candidate >= base_mhz && candidate <= 20_000 && candidate > 0).then_some(candidate)
}

fn processor_name() -> Option<String> {
    if __cpuid(0x8000_0000).eax < 0x8000_0004 {
        return None;
    }
    let mut bytes = Vec::with_capacity(48);
    for leaf in 0x8000_0002..=0x8000_0004 {
        let registers = __cpuid(leaf);
        for register in [registers.eax, registers.ebx, registers.ecx, registers.edx] {
            bytes.extend(register.to_le_bytes());
        }
    }
    let name = String::from_utf8_lossy(&bytes)
        .trim_matches(|c: char| c == '\0' || c.is_whitespace())
        .to_owned();
    (!name.is_empty()).then_some(name)
}

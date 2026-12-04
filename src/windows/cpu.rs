use std::arch::x86_64::__cpuid;
use std::ffi::c_void;
use std::mem::size_of_val;
use std::ptr::null;

use super::shared_memory::{ReadMapping, word};
use crate::Cpu;

const PROCESSOR_INFORMATION: i32 = 11;
const ALL_PROCESSOR_GROUPS: u16 = 0xffff;
const MAX_CORES: usize = 256;
const MAX_PACKAGES: usize = 128;
// Core Temp's public CoreTempSharedDataEx layout uses four-byte alignment.
const TJ_MAX: usize = MAX_CORES * 4;
const CORE_COUNT: usize = TJ_MAX + MAX_PACKAGES * 4;
const PACKAGE_COUNT: usize = CORE_COUNT + 4;
const TEMPERATURES: usize = PACKAGE_COUNT + 4;
const FLAGS: usize = TEMPERATURES + MAX_CORES * 4 + 4 * 4 + 100;
const VERSION: usize = FLAGS + 4;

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
        hottest_core_celsius: core_temperature(),
        package_temperature_celsius: super::pawnio_temperature::package_temperature(),
    })
}

fn core_temperature() -> Option<i32> {
    let mapping = ReadMapping::open("CoreTempMappingObjectEx").ok()?;
    hottest_core(&mapping.read(VERSION + 4).ok()?)
}

fn hottest_core(data: &[u8]) -> Option<i32> {
    if word(data, VERSION)? != 2 {
        return None;
    }
    let cores = word(data, CORE_COUNT)? as usize;
    let packages = word(data, PACKAGE_COUNT)? as usize;
    let count = cores.checked_mul(packages)?;
    let [fahrenheit, delta] = data[FLAGS..FLAGS + 2] else {
        return None;
    };
    if count == 0 || count > MAX_CORES || packages > MAX_PACKAGES || fahrenheit > 1 || delta > 1 {
        return None;
    }
    (0..count)
        .filter_map(|index| {
            let value = f32::from_bits(word(data, TEMPERATURES + index * 4)?);
            let absolute = if delta == 1 {
                let tj_max = word(data, TJ_MAX + (index / cores) * 4)?;
                if tj_max == 0 || !value.is_finite() || value < 0.0 {
                    return None;
                }
                tj_max as f32 - value
            } else {
                value
            };
            let celsius = if fahrenheit == 1 {
                (absolute - 32.0) * (5.0 / 9.0)
            } else {
                absolute
            };
            (1.0..=130.0)
                .contains(&celsius)
                .then(|| celsius.round() as i32)
        })
        .max()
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

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> [u8; VERSION + 4] {
        let mut data = [0; VERSION + 4];
        write(&mut data, VERSION, 2);
        write(&mut data, CORE_COUNT, 2);
        write(&mut data, PACKAGE_COUNT, 2);
        data
    }

    fn write(data: &mut [u8], offset: usize, value: u32) {
        data[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    #[test]
    fn uses_the_hottest_reported_core_across_packages() {
        let mut data = sample();
        data[FLAGS] = 1;
        for (index, value) in [95.0_f32, f32::NAN, 131.0, 104.0].into_iter().enumerate() {
            write(&mut data, TEMPERATURES + index * 4, value.to_bits());
        }
        assert_eq!(hottest_core(&data), Some(55));
    }

    #[test]
    fn checks_layout_and_applies_each_packages_own_temperature_limit() {
        let mut data = sample();
        data[FLAGS + 1] = 1;
        write(&mut data, TJ_MAX, 100);
        write(&mut data, TJ_MAX + 4, 95);
        for (index, value) in [80.0_f32, 70.0, 50.0, -20.0].into_iter().enumerate() {
            write(&mut data, TEMPERATURES + index * 4, value.to_bits());
        }
        assert_eq!(hottest_core(&data), Some(45));
        assert_eq!(hottest_core(&data[..VERSION]), None);
        write(&mut data, PACKAGE_COUNT, 129);
        assert_eq!(hottest_core(&data), None);
    }
}

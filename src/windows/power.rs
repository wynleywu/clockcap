use std::fmt;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::ptr::null_mut;
use std::str::FromStr;

use crate::cpu_policy::{Limits, PowerBackend};

const CPU_SUBGROUP: Guid = Guid::new(0x54533251, 0x82be, 0x4824, 0x96c147b60b740d00);
const CPU_MAX_FREQUENCY: [Guid; 2] = [
    Guid::new(0x75b0ae3f, 0xbce0, 0x45a7, 0x8c89c9611c25e100),
    Guid::new(0x75b0ae3f, 0xbce0, 0x45a7, 0x8c89c9611c25e101),
];
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub(crate) struct Guid {
    first: u32,
    second: u16,
    third: u16,
    tail: [u8; 8],
}

impl Guid {
    const fn new(first: u32, second: u16, third: u16, tail: u64) -> Self {
        Self {
            first,
            second,
            third,
            tail: tail.to_be_bytes(),
        }
    }
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let tail = u64::from_be_bytes(self.tail);
        write!(
            f,
            "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
            self.first,
            self.second,
            self.third,
            tail >> 48,
            tail & 0xffffffffffff
        )
    }
}

impl FromStr for Guid {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let bytes = value.as_bytes();
        if bytes.len() != 36
            || !bytes.iter().enumerate().all(|(i, byte)| match i {
                8 | 13 | 18 | 23 => *byte == b'-',
                _ => byte.is_ascii_hexdigit(),
            })
        {
            return Err("Invalid power scheme GUID".into());
        }
        let parse = |field| u64::from_str_radix(field, 16).map_err(|e| e.to_string());
        Ok(Self::new(
            parse(&value[..8])? as u32,
            parse(&value[9..13])? as u16,
            parse(&value[14..18])? as u16,
            (parse(&value[19..23])? << 48) | parse(&value[24..])?,
        ))
    }
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoCreateGuid(guid: *mut Guid) -> i32;
}

#[link(name = "powrprof")]
unsafe extern "system" {
    fn PowerReadACValueIndex(
        key: *mut u8,
        scheme: *const Guid,
        subgroup: *const Guid,
        setting: *const Guid,
        value: *mut u32,
    ) -> u32;
    fn PowerReadDCValueIndex(
        key: *mut u8,
        scheme: *const Guid,
        subgroup: *const Guid,
        setting: *const Guid,
        value: *mut u32,
    ) -> u32;
}

pub(crate) struct WindowsPower;

impl PowerBackend for WindowsPower {
    fn new_id(&self) -> Result<Guid, String> {
        let mut guid = Guid::new(0, 0, 0, 0);
        // SAFETY: CoCreateGuid writes to a valid native GUID buffer.
        let status = unsafe { CoCreateGuid(&mut guid) };
        if status < 0 {
            Err(format!("CoCreateGuid failed (0x{:08X})", status as u32))
        } else {
            Ok(guid)
        }
    }

    fn active(&self) -> Result<Guid, String> {
        powercfg(&["/getactivescheme"])?
            .split_whitespace()
            .find_map(|word| word.parse().ok())
            .ok_or_else(|| "powercfg did not return an active scheme GUID".into())
    }

    fn exists(&self, id: Guid) -> Result<bool, String> {
        Ok(powercfg(&["/list"])?
            .split_whitespace()
            .filter_map(|word| word.parse::<Guid>().ok())
            .any(|found| found == id))
    }

    fn duplicate(&mut self, source: Guid, target: Guid) -> Result<(), String> {
        powercfg(&["/duplicatescheme", &source.to_string(), &target.to_string()])?;
        powercfg(&["/changename", &target.to_string(), "ClockCap CPU Limit"]).map(drop)
    }

    fn read_limits(&self, id: Guid) -> Result<Limits, String> {
        Ok([
            Some(
                read_setting(id, CPU_MAX_FREQUENCY[0])?
                    .ok_or("Windows did not expose the primary CPU frequency setting")?,
            ),
            read_setting(id, CPU_MAX_FREQUENCY[1])?,
        ])
    }

    fn write_limits(&mut self, id: Guid, limits: Limits) -> Result<(), String> {
        for (setting, domain) in CPU_MAX_FREQUENCY.iter().zip(limits) {
            if let Some([ac, dc]) = domain {
                powercfg(&[
                    "/setacvalueindex",
                    &id.to_string(),
                    &CPU_SUBGROUP.to_string(),
                    &setting.to_string(),
                    &ac.to_string(),
                ])?;
                powercfg(&[
                    "/setdcvalueindex",
                    &id.to_string(),
                    &CPU_SUBGROUP.to_string(),
                    &setting.to_string(),
                    &dc.to_string(),
                ])?;
            }
        }
        Ok(())
    }

    fn activate(&mut self, id: Guid) -> Result<(), String> {
        powercfg(&["/setactive", &id.to_string()]).map(drop)
    }

    fn delete(&mut self, id: Guid) -> Result<(), String> {
        powercfg(&["/delete", &id.to_string()]).map(drop)
    }
}

fn read_setting(id: Guid, setting: Guid) -> Result<Option<[u32; 2]>, String> {
    let mut ac = 0;
    let mut dc = 0;
    // SAFETY: The reserved registry key is null and all GUID/value pointers
    // point to correctly laid out storage for the duration of each call.
    let (ac_status, dc_status) = unsafe {
        (
            PowerReadACValueIndex(null_mut(), &id, &CPU_SUBGROUP, &setting, &mut ac),
            PowerReadDCValueIndex(null_mut(), &id, &CPU_SUBGROUP, &setting, &mut dc),
        )
    };
    match (ac_status, dc_status) {
        (0, 0) => Ok(Some([ac, dc])),
        (2, 2) => Ok(None),
        _ => Err(format!(
            "Could not read frequency setting {setting} (AC error {ac_status}, DC error {dc_status})"
        )),
    }
}

fn powercfg(args: &[&str]) -> Result<String, String> {
    let exe = super::nvidia::system_directory()?.join("powercfg.exe");
    let output = Command::new(exe)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Could not start powercfg: {e}"))?;
    if !output.status.success() {
        return Err(format!("powercfg {} failed ({})", args[0], output.status));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

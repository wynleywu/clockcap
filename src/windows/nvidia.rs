use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use super::nvml::{CLOCK_GRAPHICS, CLOCK_MEM, Nvml};
use crate::NvidiaGpu;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const QUERY: &str = "--query-gpu=uuid,driver_version,clocks.gr,clocks.mem,temperature.gpu,name";

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
}

pub(crate) fn probe() -> Result<Vec<NvidiaGpu>, String> {
    probe_session().1
}

pub(crate) fn probe_session() -> (Result<Nvml, String>, Result<Vec<NvidiaGpu>, String>) {
    match Nvml::open() {
        Ok(nvml) => {
            let gpus = match gpus_from_nvml(&nvml) {
                Ok(gpus) => Ok(gpus),
                Err(error) => select_probe(Err(error), probe_smi()),
            };
            (Ok(nvml), gpus)
        }
        Err(error) => (Err(error.clone()), select_probe(Err(error), probe_smi())),
    }
}

fn select_probe(
    nvml: Result<Vec<NvidiaGpu>, String>,
    smi: Result<Vec<NvidiaGpu>, String>,
) -> Result<Vec<NvidiaGpu>, String> {
    match nvml {
        Ok(gpus) => Ok(gpus),
        Err(nvml_error) => match smi {
            Ok(gpus) => Ok(gpus),
            Err(smi_error) => Err(format!("{nvml_error}; nvidia-smi fallback: {smi_error}")),
        },
    }
}

fn gpus_from_nvml(nvml: &Nvml) -> Result<Vec<NvidiaGpu>, String> {
    let driver = nvml.driver_version()?;
    let count = nvml.device_count()?;
    let mut gpus = Vec::with_capacity(count as usize);
    for index in 0..count {
        let device = nvml.device_by_index(index)?;
        gpus.push(NvidiaGpu {
            name: device.name()?,
            uuid: device.uuid()?,
            driver_version: driver.clone(),
            core_mhz: device.clock_mhz(CLOCK_GRAPHICS)?,
            max_core_mhz: device.max_clock_mhz(CLOCK_GRAPHICS).unwrap_or(None),
            memory_mhz: device.clock_mhz(CLOCK_MEM)?,
            temperature_celsius: device.temperature_celsius(),
        });
    }
    Ok(gpus)
}

fn probe_smi() -> Result<Vec<NvidiaGpu>, String> {
    let executable = system_directory()?.join("nvidia-smi.exe");
    if !executable.is_file() {
        return Err("nvidia-smi.exe was not found in the Windows system directory".into());
    }
    let output = Command::new(executable)
        .args([QUERY, "--format=csv,noheader,nounits"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("Could not run nvidia-smi: {error}"))?;
    if !output.status.success() {
        let diagnostic = if output.stderr.is_empty() {
            &output.stdout
        } else {
            &output.stderr
        };
        let diagnostic = String::from_utf8_lossy(diagnostic);
        return Err(format!(
            "nvidia-smi {}: {}",
            output.status,
            diagnostic.trim()
        ));
    }

    parse_gpus(&String::from_utf8_lossy(&output.stdout))
}

pub(super) fn system_directory() -> Result<PathBuf, String> {
    let mut buffer = vec![0; 260];
    loop {
        // SAFETY: The pointer is valid for the advertised number of UTF-16 units.
        let length = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) };
        if length == 0 {
            return Err(format!(
                "GetSystemDirectoryW: {}",
                std::io::Error::last_os_error()
            ));
        }
        if (length as usize) < buffer.len() {
            return Ok(PathBuf::from(OsString::from_wide(
                &buffer[..length as usize],
            )));
        }
        buffer.resize(length as usize + 1, 0);
    }
}

fn parse_gpus(output: &str) -> Result<Vec<NvidiaGpu>, String> {
    output
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            // The five fields before the name have no commas. Keep the entire name
            // so a comma in a device name cannot shift the clock columns.
            let fields: Vec<_> = line.splitn(6, ',').map(str::trim).collect();
            let [uuid, driver, core, memory, temperature, name] = fields.as_slice() else {
                return Err("Unexpected nvidia-smi GPU query format".into());
            };
            if !uuid.starts_with("GPU-") || driver.is_empty() || name.is_empty() {
                return Err("Invalid identity in nvidia-smi GPU query".into());
            }
            Ok(NvidiaGpu {
                name: name.trim_matches('"').replace("\"\"", "\""),
                uuid: (*uuid).into(),
                driver_version: (*driver).into(),
                core_mhz: parse_clock(core)?,
                max_core_mhz: None,
                memory_mhz: parse_clock(memory)?,
                temperature_celsius: temperature.parse::<u32>().ok().filter(|&c| c <= 150),
            })
        })
        .collect()
}

fn parse_clock(value: &str) -> Result<Option<u32>, String> {
    match value {
        "[N/A]" | "N/A" | "[Not Supported]" => Ok(None),
        _ => value
            .parse()
            .map(Some)
            .map_err(|_| format!("Invalid nvidia-smi MHz value: {value}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_multiple_gpus_and_unavailable_clocks() {
        let data = "GPU-a, 610.88, 210, 405, 36, NVIDIA GeForce RTX 3090\r\n\
                    GPU-b, 610.88, [N/A], 800, [N/A], \"Adapter, B\"\r\n";
        let gpus = parse_gpus(data).unwrap();
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[0].core_mhz, Some(210));
        assert_eq!(gpus[0].temperature_celsius, Some(36));
        assert_eq!(gpus[1].name, "Adapter, B");
        assert_eq!(gpus[1].core_mhz, None);
        assert_eq!(gpus[1].memory_mhz, Some(800));
        assert_eq!(gpus[1].temperature_celsius, None);
    }

    #[test]
    fn rejects_malformed_output_instead_of_reporting_fake_clocks() {
        assert!(parse_gpus("GPU-a, 610.88, 210").is_err());
        assert!(parse_gpus("GPU-a, 610.88, unknown, 405, 36, Adapter").is_err());
    }

    #[test]
    fn nvml_success_is_used_even_when_smi_fails() {
        let nvml = Ok(vec![NvidiaGpu {
            name: "NVML GPU".into(),
            uuid: "GPU-a".into(),
            driver_version: "610.88".into(),
            core_mhz: Some(210),
            max_core_mhz: Some(1980),
            memory_mhz: Some(405),
            temperature_celsius: Some(36),
        }]);
        let selected = select_probe(nvml, Err("smi missing".into())).unwrap();
        assert_eq!(selected[0].name, "NVML GPU");
    }

    #[test]
    fn smi_is_used_when_nvml_fails() {
        let smi = parse_gpus("GPU-a, 610.88, 210, 405, 36, Adapter").unwrap();
        let selected = select_probe(Err("nvml missing".into()), Ok(smi)).unwrap();
        assert_eq!(selected[0].name, "Adapter");
    }

    #[test]
    fn both_probe_failures_are_reported() {
        let error =
            select_probe(Err("nvml missing".into()), Err("smi missing".into())).unwrap_err();
        assert!(error.contains("nvml missing"));
        assert!(error.contains("nvidia-smi fallback: smi missing"));
    }
}

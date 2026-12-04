use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use crate::NvidiaGpu;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const QUERY: &str = "--query-gpu=uuid,driver_version,clocks.gr,clocks.mem,name";

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
}

pub(crate) fn probe() -> Result<Vec<NvidiaGpu>, String> {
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
            // The four fields before the name have no commas. Keep the entire name
            // so a comma in a device name cannot shift the clock columns.
            let fields: Vec<_> = line.splitn(5, ',').map(str::trim).collect();
            let [uuid, driver, core, memory, name] = fields.as_slice() else {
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
                memory_mhz: parse_clock(memory)?,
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
        let data = "GPU-a, 610.88, 210, 405, NVIDIA GeForce RTX 3090\r\n\
                    GPU-b, 610.88, [N/A], 800, \"Adapter, B\"\r\n";
        let gpus = parse_gpus(data).unwrap();
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[0].core_mhz, Some(210));
        assert_eq!(gpus[1].name, "Adapter, B");
        assert_eq!(gpus[1].core_mhz, None);
        assert_eq!(gpus[1].memory_mhz, Some(800));
    }

    #[test]
    fn rejects_malformed_output_instead_of_reporting_fake_clocks() {
        assert!(parse_gpus("GPU-a, 610.88, 210").is_err());
        assert!(parse_gpus("GPU-a, 610.88, unknown, 405, Adapter").is_err());
    }
}

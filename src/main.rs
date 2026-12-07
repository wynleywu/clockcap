use std::process::ExitCode;

#[cfg(all(windows, target_arch = "x86_64"))]
mod status_json;

const USAGE: &str = "Usage:\n  clockcap probe [--json]\n  clockcap dashboard --json [--gpu <GPU-UUID|AMD-ID>]\n  clockcap cpu status [--json]\n  clockcap cpu apply <MHz>\n  clockcap cpu apply <1-100>% --base-mhz <MHz>\n  clockcap cpu restore [--if-scheme <GUID>]\n  clockcap gpu offset status <GPU-UUID> [--json]\n  clockcap gpu offset apply <GPU-UUID> <negative-MHz>\n  clockcap gpu offset restore <GPU-UUID> [--if-record <ID>]\n  clockcap gpu offset dismiss <GPU-UUID> --confirm [--if-record <ID>]\n  clockcap gpu amd status <AMD-ID> [--json]\n  clockcap gpu amd apply <AMD-ID> <max-MHz>\n  clockcap gpu amd restore <AMD-ID> [--if-record <ID>]\n  clockcap gpu amd dismiss <AMD-ID> --confirm [--if-record <ID>]";

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    match (
        args.next().as_deref().and_then(std::ffi::OsStr::to_str),
        args.next(),
    ) {
        (Some("probe"), None) => run_probe(),
        #[cfg(all(windows, target_arch = "x86_64"))]
        (Some("probe"), Some(flag)) if flag == "--json" && args.next().is_none() => {
            status_json::print_probe(clockcap::probe())
        }
        #[cfg(all(windows, target_arch = "x86_64"))]
        (Some("dashboard"), Some(flag)) if flag == "--json" => run_dashboard(args.collect()),
        (Some("cpu"), Some(action)) => run_cpu(action.to_str(), args.collect()),
        (Some("gpu"), Some(group)) if group == "offset" => run_gpu_offset(args.collect()),
        (Some("gpu"), Some(group)) if group == "amd" => run_gpu_amd(args.collect()),
        (None | Some("-h" | "--help"), None) => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        (Some("-V" | "--version"), None) => {
            println!("clockcap {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn run_dashboard(args: Vec<std::ffi::OsString>) -> ExitCode {
    let args: Option<Vec<&str>> = args.iter().map(|arg| arg.to_str()).collect();
    match args.as_deref() {
        Some([]) => status_json::print_dashboard(clockcap::dashboard(None)),
        Some(["--gpu", uuid]) => status_json::print_dashboard(clockcap::dashboard(Some(uuid))),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn run_gpu_offset(args: Vec<std::ffi::OsString>) -> ExitCode {
    use clockcap::gpu_offset::{self, GpuApplied};

    let args: Option<Vec<&str>> = args.iter().map(|arg| arg.to_str()).collect();
    let result = match args.as_deref() {
        Some(["status", uuid, "--json"]) => return status_json::print_gpu(gpu_offset::status(uuid)),
        Some(["status", uuid]) => gpu_offset::status(uuid).and_then(format_gpu_status),
        Some(["restore", uuid]) => gpu_offset::restore(uuid).map(format_gpu_restore),
        Some(["restore", uuid, "--if-record", id]) => gpu_offset::restore_if_record(uuid, id).map(format_gpu_restore),
        Some(["apply", uuid, mhz]) => mhz
            .parse()
            .map_err(|_| "Expected a negative whole number in MHz".into())
            .and_then(|offset| gpu_offset::apply(uuid, offset))
            .map(|result| match result {
                GpuApplied::AlreadyPresent { mhz } =>
                    format!("GRAPHICS offset already reads {mhz} MHz across P0–P15"),
                GpuApplied::Applied { original_mhz, verified_mhz } =>
                    format!("GRAPHICS offset applied and verified on P0–P15: {verified_mhz} MHz\nSaved original offset: {original_mhz} MHz"),
            }),
        Some(["dismiss", uuid, "--confirm"]) => gpu_offset::dismiss_recovery(uuid).map(format_dismissal),
        Some(["dismiss", uuid, "--confirm", "--if-record", id]) =>
            gpu_offset::dismiss_recovery_if_record(uuid, id).map(format_dismissal),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    print_result(result)
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn format_dismissal(result: clockcap::gpu_offset::RecoveryDismissal) -> String {
    use clockcap::gpu_offset::RecoveryDismissal;
    match result {
        RecoveryDismissal::NoRecord => "No ClockCap GPU offset recovery record".into(),
        RecoveryDismissal::Dismissed(record) => format!(
            "Dismissed recovery for {} ({} -> {} MHz). No GPU settings were changed.",
            record.uuid, record.original, record.requested
        ),
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn format_gpu_restore(result: clockcap::gpu_offset::GpuRestore) -> String {
    use clockcap::gpu_offset::GpuRestore;
    match result {
        GpuRestore::NoRecord => "No ClockCap GPU offset recovery record".into(),
        GpuRestore::OriginalAlreadyPresent { mhz } => {
            format!("Original GPU offset is already present: {mhz} MHz")
        }
        GpuRestore::Restored { mhz } => {
            format!("Restored the original GRAPHICS offset on P0–P15: {mhz} MHz")
        }
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn format_gpu_status(status: clockcap::gpu_offset::GpuStatus) -> Result<String, String> {
    use clockcap::gpu_offset::RecoveryState;

    let mut output = match status.observation {
        Ok(gpu) => {
            let header = format!("{} (driver {})", gpu.model, gpu.driver);
            match gpu.offsets {
                Ok(snapshot) => {
                    let values = snapshot.values;
                    let offsets = if values.iter().all(|&value| value == values[0]) {
                        format!("GRAPHICS offset P0–P15: {} MHz", values[0])
                    } else {
                        format!("GRAPHICS offsets P0–P15 (MHz): {values:?}")
                    };
                    format!(
                        "{header}\n{offsets}\nDriver offset range: {} to {} MHz",
                        snapshot.minimum, snapshot.maximum
                    )
                }
                Err(error) if status.recovery.is_some() => {
                    format!("{header}\nGPU readback unavailable: {error}")
                }
                Err(error) => return Err(error),
            }
        }
        Err(error) if status.recovery.is_some() => format!("GPU readback unavailable: {error}"),
        Err(error) => return Err(error),
    };
    let Some(pending) = status.recovery else {
        return Ok(output);
    };
    let record = pending.record;
    let state = match pending.state {
        RecoveryState::DifferentDevice => "record belongs to another GPU",
        RecoveryState::DriverChanged => "NVIDIA driver version changed",
        RecoveryState::ReadbackUnavailable => "current offsets could not be read",
        RecoveryState::DeviceNotVerified => "restore is not verified on this GPU and driver",
        RecoveryState::OriginalAlreadyPresent => "original value is already present",
        RecoveryState::OffsetChanged => "current offsets differ from both saved values",
        RecoveryState::OriginalOutsideRange => "original value is outside the current driver range",
        RecoveryState::ReadyToRestore => {
            "current offsets match the requested value; ready to restore"
        }
    };
    output.push_str(&format!(
        "\nPending recovery for {} (driver {})\n  Original: {} MHz | Requested: {} MHz\n  State: {state}",
        record.uuid, record.driver, record.original, record.requested
    ));
    match pending.state {
        RecoveryState::ReadyToRestore | RecoveryState::OriginalAlreadyPresent => {
            output.push_str(&format!("\n  Restore: clockcap gpu offset restore {}", record.uuid));
        }
        RecoveryState::DifferentDevice => {}
        _ => output.push_str(&format!(
            "\n  End recovery without changing GPU settings: clockcap gpu offset dismiss {} --confirm",
            record.uuid
        )),
    }
    Ok(output)
}

#[cfg(not(all(windows, target_arch = "x86_64")))]
fn run_gpu_offset(_: Vec<std::ffi::OsString>) -> ExitCode {
    eprintln!("GPU offset operations require Windows x64.");
    ExitCode::FAILURE
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn run_gpu_amd(args: Vec<std::ffi::OsString>) -> ExitCode {
    use clockcap::gpu_amd::{self, AmdGpuApplied, AmdGpuRestore, AmdRecoveryDismissal};

    let args: Option<Vec<&str>> = args.iter().map(|arg| arg.to_str()).collect();
    let result = match args.as_deref() {
        Some(["status", id, "--json"]) => return status_json::print_amd_gpu(gpu_amd::status(id)),
        Some(["status", id]) => gpu_amd::status(id).and_then(format_amd_status),
        Some(["restore", id]) => gpu_amd::restore(id).map(format_amd_restore),
        Some(["restore", id, "--if-record", record]) => {
            gpu_amd::restore_if_record(id, record).map(format_amd_restore)
        }
        Some(["apply", id, mhz]) => mhz
            .parse()
            .map_err(|_| "Expected a positive whole number in MHz".into())
            .and_then(|clock| gpu_amd::apply(id, clock))
            .map(|result| match result {
                AmdGpuApplied::AlreadyPresent { mhz } => {
                    format!("AMD GPU max clock already reads {mhz} MHz")
                }
                AmdGpuApplied::Applied {
                    original_mhz,
                    verified_mhz,
                } => format!(
                    "AMD GPU max clock applied and verified: {verified_mhz} MHz\nSaved original max clock: {original_mhz} MHz"
                ),
            }),
        Some(["dismiss", id, "--confirm"]) => {
            gpu_amd::dismiss_recovery(id).map(format_amd_dismissal)
        }
        Some(["dismiss", id, "--confirm", "--if-record", record]) => {
            gpu_amd::dismiss_recovery_if_record(id, record).map(format_amd_dismissal)
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    return print_result(result);

    fn format_amd_restore(result: AmdGpuRestore) -> String {
        match result {
            AmdGpuRestore::NoRecord => "No ClockCap AMD GPU recovery record".into(),
            AmdGpuRestore::OriginalAlreadyPresent { mhz } => {
                format!("Original AMD GPU max clock is already present: {mhz} MHz")
            }
            AmdGpuRestore::Restored { mhz } => {
                format!("Restored original AMD GPU factory max clock: {mhz} MHz")
            }
        }
    }

    fn format_amd_dismissal(result: AmdRecoveryDismissal) -> String {
        match result {
            AmdRecoveryDismissal::NoRecord => "No ClockCap AMD GPU recovery record".into(),
            AmdRecoveryDismissal::Dismissed(record) => format!(
                "Dismissed recovery for {} ({} -> {} MHz). No GPU settings were changed.",
                record.device_id, record.original_mhz, record.requested_mhz
            ),
        }
    }

    fn format_amd_status(status: clockcap::gpu_amd::AmdGpuStatus) -> Result<String, String> {
        let mut output = match status.observation {
            Ok(gpu) => {
                let header = format!("{} (driver {})", gpu.model, gpu.driver);
                match gpu.clock {
                    Ok(snap) => format!(
                        "{header}\nMax graphics clock: {} MHz (range {} to {} MHz, step {} MHz, factory: {})",
                        snap.current_max_mhz,
                        snap.min_limit_mhz,
                        snap.max_limit_mhz,
                        snap.step_mhz,
                        snap.is_at_factory
                    ),
                    Err(error) if status.recovery.is_some() => {
                        format!("{header}\nAMD GPU readback unavailable: {error}")
                    }
                    Err(error) => return Err(error),
                }
            }
            Err(error) if status.recovery.is_some() => {
                format!("AMD GPU readback unavailable: {error}")
            }
            Err(error) => return Err(error),
        };
        if let Some(pending) = status.recovery {
            output.push_str(&format!(
                "\nPending recovery for {} (original {} MHz, requested {} MHz, state {:?})",
                pending.record.device_id,
                pending.record.original_mhz,
                pending.record.requested_mhz,
                pending.state
            ));
        }
        Ok(output)
    }
}

#[cfg(not(all(windows, target_arch = "x86_64")))]
fn run_gpu_amd(_: Vec<std::ffi::OsString>) -> ExitCode {
    eprintln!("AMD GPU operations require Windows x64.");
    ExitCode::FAILURE
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn run_cpu(action: Option<&str>, args: Vec<std::ffi::OsString>) -> ExitCode {
    use clockcap::cpu_policy;

    let result = match (action, args.as_slice()) {
        (Some("status"), [flag]) if flag == "--json" => {
            return status_json::print_cpu(cpu_policy::status());
        }
        (Some("status"), []) => cpu_policy::status().map(|status| {
            let mut output = format!(
                "Active power scheme: {}\n{}",
                status.active_scheme,
                format_limits(status.limits)
            );
            if let Some(recovery) = status.recovery {
                let relationship = if recovery.clockcap_scheme_active {
                    "active"
                } else {
                    "inactive"
                };
                output.push_str(&format!(
                    "\nClockCap recovery record: {relationship}, requested {} MHz",
                    recovery.requested_mhz
                ));
            }
            output
        }),
        (Some("restore"), []) => cpu_policy::restore().map(format_cpu_restore),
        (Some("restore"), [flag, scheme]) if flag == "--if-scheme" => scheme
            .to_str()
            .ok_or_else(|| "Expected a power scheme GUID".into())
            .and_then(cpu_policy::restore_if_scheme)
            .map(format_cpu_restore),
        (Some("apply"), [mhz]) => mhz
            .to_str()
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| "Expected a whole number in MHz, or <percent>% --base-mhz <MHz>".into())
            .and_then(cpu_policy::apply)
            .map(format_cpu_applied),
        (Some("apply"), [percent, flag, base]) if flag == "--base-mhz" => {
            let percent = percent
                .to_str()
                .and_then(|value| value.strip_suffix('%'))
                .and_then(|value| value.parse().ok());
            let base = base.to_str().and_then(|value| value.parse().ok());
            match (percent, base) {
                (Some(percent), Some(base)) => {
                    cpu_policy::apply_percent(percent, base).map(format_cpu_applied)
                }
                _ => Err("Expected <percent>% --base-mhz <MHz>, both as whole numbers".into()),
            }
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    print_result(result)
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn format_cpu_restore(result: clockcap::cpu_policy::CpuRestore) -> String {
    use clockcap::cpu_policy::CpuRestore;
    match result {
        CpuRestore::NoRecord => "No ClockCap CPU recovery record".into(),
        CpuRestore::OriginalSchemeRestored => "Restored the original power scheme".into(),
        CpuRestore::CurrentSchemeKept => {
            "Kept the current power scheme and finished ClockCap cleanup".into()
        }
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn format_limits(limits: [Option<clockcap::cpu_policy::FrequencyClassLimit>; 2]) -> String {
    fn display(mhz: u32) -> String {
        if mhz == 0 {
            "no explicit cap".into()
        } else {
            format!("{mhz} MHz")
        }
    }
    limits
        .into_iter()
        .enumerate()
        .map(|(index, domain)| match domain {
            Some(limit) => format!(
                "CPU frequency class {index}: AC {}, DC {}",
                display(limit.ac_mhz),
                display(limit.dc_mhz)
            ),
            None => format!("CPU frequency class {index}: setting unavailable"),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn format_cpu_applied(applied: clockcap::cpu_policy::CpuApplied) -> String {
    let mut output = String::new();
    if let Some(percent) = applied.percentage {
        output.push_str(&format!(
            "{}% of {} MHz -> {} MHz\n",
            percent.percent, percent.base_mhz, applied.requested_mhz
        ));
    }
    output.push_str(
        "CPU frequency policy applied and read back. Runtime frequency has not been verified.\n",
    );
    output.push_str(&format_limits(applied.verified_limits));
    output
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn print_result(result: Result<String, String>) -> ExitCode {
    match result {
        Ok(output) => {
            println!("{output}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(all(windows, target_arch = "x86_64")))]
fn run_cpu(_: Option<&str>, _: Vec<std::ffi::OsString>) -> ExitCode {
    eprintln!("CPU policy operations require Windows x64.");
    ExitCode::FAILURE
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn run_probe() -> ExitCode {
    let report = clockcap::probe();
    println!("ClockCap hardware probe (read-only)");

    match report.cpu {
        Ok(cpu) => {
            println!("CPU: {}", cpu.name.as_deref().unwrap_or("name unavailable"));
            let minimum = cpu.reported_mhz.start();
            let maximum = cpu.reported_mhz.end();
            let frequency = if minimum == maximum {
                format!("{minimum} MHz")
            } else {
                format!("{minimum}–{maximum} MHz")
            };
            println!(
                "  Windows power-management reading: {frequency} ({} logical CPUs sampled)",
                cpu.sampled_logical_processors
            );
        }
        Err(error) => println!("CPU frequency unavailable: {error}"),
    }

    println!("Windows display adapter names (current session):");
    if report.windows_display_adapters.is_empty() {
        println!("  No display adapters returned");
    }
    for name in report.windows_display_adapters {
        println!("  {name}");
    }

    println!("NVIDIA telemetry (nvidia-smi):");
    match report.nvidia_gpus {
        Ok(gpus) => {
            if gpus.is_empty() {
                println!("  No NVIDIA GPUs returned");
            }
            for gpu in gpus {
                println!(
                    "  {} (driver {}, {})",
                    gpu.name, gpu.driver_version, gpu.uuid
                );
                println!(
                    "    Core: {} | Memory: {}",
                    mhz(gpu.core_mhz),
                    mhz(gpu.memory_mhz)
                );
            }
        }
        Err(error) => println!("  Unavailable: {error}"),
    }

    println!("AMD telemetry (ADLX):");
    match report.amd_gpus {
        Ok(gpus) => {
            if gpus.is_empty() {
                println!("  No AMD GPUs returned");
            }
            for gpu in gpus {
                println!("  {} (driver {}, {})", gpu.name, gpu.driver_version, gpu.id);
                println!(
                    "    Core: {} | Max: {} | Memory: {}",
                    mhz(gpu.core_mhz),
                    mhz(gpu.max_core_mhz),
                    mhz(gpu.memory_mhz)
                );
            }
        }
        Err(error) => println!("  Unavailable: {error}"),
    }
    ExitCode::SUCCESS
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn mhz(value: Option<u32>) -> String {
    value.map_or_else(|| "unavailable".into(), |mhz| format!("{mhz} MHz"))
}

#[cfg(not(all(windows, target_arch = "x86_64")))]
fn run_probe() -> ExitCode {
    eprintln!("The hardware probe currently requires Windows x64.");
    ExitCode::FAILURE
}

#[cfg(all(test, windows, target_arch = "x86_64"))]
mod tests {
    use super::*;
    use clockcap::gpu_offset::{
        GpuObservation, GpuStatus, OffsetSnapshot, PendingRecovery, RecoveryRecord, RecoveryState,
    };

    #[test]
    fn renders_a_conflict_with_current_value_and_dismiss_command() {
        let uuid = "GPU-00000000-0000-0000-0000-000000000001";
        let output = format_gpu_status(GpuStatus {
            uuid: uuid.into(),
            observation: Ok(GpuObservation {
                model: "NVIDIA GeForce RTX 3090".into(),
                driver: "610.88".into(),
                offset_write_verified: true,
                offsets: Ok(OffsetSnapshot {
                    values: [0; 16],
                    minimum: -1000,
                    maximum: 1000,
                }),
            }),
            recovery: Some(PendingRecovery {
                record: RecoveryRecord {
                    id: None,
                    uuid: uuid.into(),
                    driver: "610.88".into(),
                    original: -50,
                    requested: -100,
                },
                state: RecoveryState::OffsetChanged,
            }),
        })
        .unwrap();
        assert!(output.contains("GRAPHICS offset P0–P15: 0 MHz"));
        assert!(output.contains("Original: -50 MHz | Requested: -100 MHz"));
        assert!(output.contains(&format!("clockcap gpu offset dismiss {uuid} --confirm")));
        assert!(!output.contains("clockcap gpu offset restore"));
    }
}

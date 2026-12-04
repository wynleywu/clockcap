use std::process::ExitCode;

const USAGE: &str =
    "Usage: clockcap probe\n\nRead CPU and GPU information without changing hardware settings.";

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    match (
        args.next().as_deref().and_then(std::ffi::OsStr::to_str),
        args.next(),
    ) {
        (Some("probe"), None) => run_probe(),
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

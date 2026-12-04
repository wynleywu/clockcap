use std::process::ExitCode;

const USAGE: &str = "Usage:\n  clockcap probe\n  clockcap cpu status\n  clockcap cpu apply <MHz>\n  clockcap cpu apply <1-100>% --base-mhz <MHz>\n  clockcap cpu restore\n  clockcap gpu offset status <GPU-UUID>\n  clockcap gpu offset apply <GPU-UUID> <negative-MHz>\n  clockcap gpu offset restore <GPU-UUID>";

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    match (
        args.next().as_deref().and_then(std::ffi::OsStr::to_str),
        args.next(),
    ) {
        (Some("probe"), None) => run_probe(),
        (Some("cpu"), Some(action)) => run_cpu(action.to_str(), args.collect()),
        (Some("gpu"), Some(group)) if group == "offset" => run_gpu_offset(args.collect()),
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
fn run_gpu_offset(args: Vec<std::ffi::OsString>) -> ExitCode {
    use clockcap::gpu_offset;

    let args: Option<Vec<&str>> = args.iter().map(|arg| arg.to_str()).collect();
    let result = match args.as_deref() {
        Some(["status", uuid]) => gpu_offset::status(uuid),
        Some(["restore", uuid]) => gpu_offset::restore(uuid),
        Some(["apply", uuid, mhz]) => mhz
            .parse()
            .map_err(|_| "Expected a negative whole number in MHz".into())
            .and_then(|offset| gpu_offset::apply(uuid, offset)),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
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
fn run_gpu_offset(_: Vec<std::ffi::OsString>) -> ExitCode {
    eprintln!("GPU offset operations require Windows x64.");
    ExitCode::FAILURE
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn run_cpu(action: Option<&str>, args: Vec<std::ffi::OsString>) -> ExitCode {
    use clockcap::cpu_policy;

    let result = match (action, args.as_slice()) {
        (Some("status"), []) => cpu_policy::status(),
        (Some("restore"), []) => cpu_policy::restore(),
        (Some("apply"), [mhz]) => mhz
            .to_str()
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| "Expected a whole number in MHz, or <percent>% --base-mhz <MHz>".into())
            .and_then(cpu_policy::apply),
        (Some("apply"), [percent, flag, base]) if flag == "--base-mhz" => {
            let percent = percent
                .to_str()
                .and_then(|value| value.strip_suffix('%'))
                .and_then(|value| value.parse().ok());
            let base = base.to_str().and_then(|value| value.parse().ok());
            match (percent, base) {
                (Some(percent), Some(base)) => cpu_policy::apply_percent(percent, base),
                _ => Err("Expected <percent>% --base-mhz <MHz>, both as whole numbers".into()),
            }
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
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

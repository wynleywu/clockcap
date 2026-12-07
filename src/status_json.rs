use std::fmt::Write;
use std::process::ExitCode;

use clockcap::cpu_policy::{CpuRecoveryState, CpuStatus};
use clockcap::gpu_amd::{AmdGpuStatus, AmdRecoveryState};
use clockcap::gpu_offset::{GpuStatus, RecoveryState};
use clockcap::{DashboardReport, ProbeReport};

const CPU: &str = "cpu_status";
const GPU: &str = "gpu_offset_status";
const AMD_GPU: &str = "gpu_amd_status";

pub(super) fn print_probe(report: ProbeReport) -> ExitCode {
    println!("{}", probe_json(&report));
    ExitCode::SUCCESS
}

pub(super) fn print_dashboard(report: DashboardReport) -> ExitCode {
    let gpu = match report.gpu {
        Some(Ok(status)) => gpu_json(&status, gpu_ok(&status)),
        Some(Err(error)) => error_json(GPU, &error),
        None => "null".into(),
    };
    let amd_gpu = match report.amd_gpu {
        Some(Ok(status)) => amd_gpu_json(&status, amd_gpu_ok(&status)),
        Some(Err(error)) => error_json(AMD_GPU, &error),
        None => "null".into(),
    };
    let curve = nullable(report.gpu_curve.map(|curve| {
        format!(
            "{{\"driver_mhz\":{},\"afterburner_mhz\":{},\"conflict\":{},\"error\":{}}}",
            nullable(curve.driver_mhz.map(|value| value.to_string())),
            nullable(curve.afterburner_mhz.map(|value| value.to_string())),
            curve.conflict,
            nullable(curve.error.as_deref().map(quote))
        )
    }));
    println!(
        "{{\"schema_version\":1,\"kind\":\"dashboard\",\"ok\":true,\"gpu_uuid\":{},\"probe\":{},\"cpu\":{},\"gpu\":{gpu},\"gpu_curve\":{curve},\"amd_gpu\":{amd_gpu}}}",
        nullable(report.gpu_uuid.as_deref().map(quote)),
        probe_json(&report.probe),
        match report.cpu {
            Ok(status) => cpu_json(&status),
            Err(error) => error_json(CPU, &error),
        }
    );
    ExitCode::SUCCESS
}

fn probe_json(report: &ProbeReport) -> String {
    let cpu = nullable(report.cpu.as_ref().ok().map(|cpu| format!(
        "{{\"name\":{},\"minimum_mhz\":{},\"maximum_mhz\":{},\"max_turbo_mhz\":{},\"sampled_logical_processors\":{},\"hottest_core_celsius\":{},\"package_temperature_celsius\":{}}}",
        nullable(cpu.name.as_deref().map(quote)), cpu.reported_mhz.start(), cpu.reported_mhz.end(),
        nullable(cpu.max_turbo_mhz.map(|mhz| mhz.to_string())),
        cpu.sampled_logical_processors,
        nullable(cpu.hottest_core_celsius.map(|celsius| celsius.to_string())),
        nullable(cpu.package_temperature_celsius.map(|celsius| celsius.to_string()))
    )));
    let cpu_error = nullable(report.cpu.as_ref().err().map(|error| quote(error)));
    let adapters = report
        .windows_display_adapters
        .iter()
        .map(|name| quote(name))
        .collect::<Vec<_>>()
        .join(",");
    let nvidia =
        nullable(report.nvidia_gpus.as_ref().ok().map(|gpus| {
            let entries = gpus.iter().map(|gpu| format!(
            "{{\"name\":{},\"uuid\":{},\"driver\":{},\"core_mhz\":{},\"max_core_mhz\":{},\"memory_mhz\":{},\"temperature_celsius\":{}}}",
            quote(&gpu.name), quote(&gpu.uuid), quote(&gpu.driver_version),
            nullable(gpu.core_mhz.map(|mhz| mhz.to_string())),
            nullable(gpu.max_core_mhz.map(|mhz| mhz.to_string())),
            nullable(gpu.memory_mhz.map(|mhz| mhz.to_string())),
            nullable(gpu.temperature_celsius.map(|celsius| celsius.to_string()))
        )).collect::<Vec<_>>().join(",");
            format!("[{entries}]")
        }));
    let gpu_error = nullable(report.nvidia_gpus.as_ref().err().map(|error| quote(error)));
    let amd = nullable(report.amd_gpus.as_ref().ok().map(|gpus| {
        let entries = gpus
            .iter()
            .map(|gpu| {
                format!(
                    "{{\"name\":{},\"id\":{},\"driver\":{},\"core_mhz\":{},\"max_core_mhz\":{},\"memory_mhz\":{},\"temperature_celsius\":{}}}",
                    quote(&gpu.name),
                    quote(&gpu.id),
                    quote(&gpu.driver_version),
                    nullable(gpu.core_mhz.map(|mhz| mhz.to_string())),
                    nullable(gpu.max_core_mhz.map(|mhz| mhz.to_string())),
                    nullable(gpu.memory_mhz.map(|mhz| mhz.to_string())),
                    nullable(gpu.temperature_celsius.map(|celsius| celsius.to_string()))
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        format!("[{entries}]")
    }));
    let amd_error = nullable(report.amd_gpus.as_ref().err().map(|error| quote(error)));
    format!(
        "{{\"schema_version\":1,\"kind\":\"probe\",\"ok\":true,\"cpu\":{cpu},\"cpu_error\":{cpu_error},\"display_adapters\":[{adapters}],\"nvidia_gpus\":{nvidia},\"nvidia_error\":{gpu_error},\"amd_gpus\":{amd},\"amd_error\":{amd_error}}}"
    )
}

pub(super) fn print_cpu(status: Result<CpuStatus, String>) -> ExitCode {
    let status = match status {
        Ok(status) => status,
        Err(error) => return print_error(CPU, &error),
    };
    println!("{}", cpu_json(&status));
    ExitCode::SUCCESS
}

pub(super) fn print_gpu(status: Result<GpuStatus, String>) -> ExitCode {
    let status = match status {
        Ok(status) => status,
        Err(error) => return print_error(GPU, &error),
    };
    let ok = gpu_ok(&status);
    println!("{}", gpu_json(&status, ok));
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

pub(super) fn print_amd_gpu(status: Result<AmdGpuStatus, String>) -> ExitCode {
    let status = match status {
        Ok(status) => status,
        Err(error) => return print_error(AMD_GPU, &error),
    };
    let ok = amd_gpu_ok(&status);
    println!("{}", amd_gpu_json(&status, ok));
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn amd_gpu_ok(status: &AmdGpuStatus) -> bool {
    status
        .observation
        .as_ref()
        .is_ok_and(|gpu| gpu.clock.is_ok())
        || status.recovery.is_some()
}

fn amd_gpu_json(status: &AmdGpuStatus, ok: bool) -> String {
    let observation = nullable(status.observation.as_ref().ok().map(|gpu| {
        let clock = nullable(gpu.clock.as_ref().ok().map(|snap| {
            format!(
                "{{\"current_max_mhz\":{},\"minimum_mhz\":{},\"maximum_mhz\":{},\"step_mhz\":{},\"is_at_factory\":{}}}",
                snap.current_max_mhz,
                snap.min_limit_mhz,
                snap.max_limit_mhz,
                snap.step_mhz,
                snap.is_at_factory
            )
        }));
        let error = nullable(gpu.clock.as_ref().err().map(|error| quote(error)));
        format!(
            "{{\"model\":{},\"driver\":{},\"can_write_clock\":{},\"clock\":{clock},\"clock_error\":{error}}}",
            quote(&gpu.model),
            quote(&gpu.driver),
            gpu.can_write_clock
        )
    }));
    let error = nullable(status.observation.as_ref().err().map(|error| quote(error)));
    let recovery = nullable(status.recovery.as_ref().map(|pending| {
        format!(
            concat!(
                "{{\"device_id\":{},\"driver\":{},\"original_mhz\":{},",
                "\"requested_mhz\":{},\"state\":{},\"id\":{}}}"
            ),
            quote(&pending.record.device_id),
            quote(&pending.record.driver),
            pending.record.original_mhz,
            pending.record.requested_mhz,
            quote(amd_recovery_state(&pending.state)),
            quote(&pending.record.id)
        )
    }));
    format!(
        concat!(
            "{{\"schema_version\":1,\"kind\":{},\"ok\":{ok},\"device_id\":{},",
            "\"observation\":{observation},\"observation_error\":{error},\"recovery\":{recovery}}}"
        ),
        quote(AMD_GPU),
        quote(&status.device_id),
        ok = ok,
        observation = observation,
        error = error,
        recovery = recovery
    )
}

fn amd_recovery_state(state: &AmdRecoveryState) -> &'static str {
    match state {
        AmdRecoveryState::DifferentDevice => "different_device",
        AmdRecoveryState::DriverChanged => "driver_changed",
        AmdRecoveryState::ReadbackUnavailable => "readback_unavailable",
        AmdRecoveryState::OriginalAlreadyPresent => "original_already_present",
        AmdRecoveryState::ClockChanged => "clock_changed",
        AmdRecoveryState::OriginalOutsideRange => "original_outside_range",
        AmdRecoveryState::ReadyToRestore => "ready_to_restore",
    }
}

fn gpu_ok(status: &GpuStatus) -> bool {
    status
        .observation
        .as_ref()
        .is_ok_and(|gpu| gpu.offsets.is_ok())
        || status.recovery.is_some()
}

fn print_error(kind: &str, error: &str) -> ExitCode {
    println!("{}", error_json(kind, error));
    ExitCode::FAILURE
}

fn error_json(kind: &str, error: &str) -> String {
    format!(
        "{{\"schema_version\":1,\"kind\":{},\"ok\":false,\"error\":{}}}",
        quote(kind),
        quote(error)
    )
}

fn cpu_json(status: &CpuStatus) -> String {
    let limits = status.limits.each_ref().map(|limit| {
        nullable(limit.as_ref().map(|entry| {
            format!(
                "{{\"ac_mhz\":{},\"dc_mhz\":{}}}",
                entry.ac_mhz, entry.dc_mhz
            )
        }))
    });
    let recovery = nullable(status.recovery.as_ref().map(|record| {
        format!(
            concat!(
                "{{\"original_scheme\":{},\"clockcap_scheme\":{},",
                "\"requested_mhz\":{},\"clockcap_scheme_active\":{},",
                "\"original_scheme_exists\":{},\"state\":{}}}"
            ),
            quote(&record.original_scheme),
            quote(&record.clockcap_scheme),
            record.requested_mhz,
            record.clockcap_scheme_active,
            record.original_scheme_exists,
            quote(cpu_recovery_state(&record.state))
        )
    }));
    format!(
        concat!(
            "{{\"schema_version\":1,\"kind\":{},\"ok\":true,",
            "\"active_scheme\":{},\"frequency_classes\":[{},{}],\"recovery\":{}}}"
        ),
        quote(CPU),
        quote(&status.active_scheme),
        limits[0],
        limits[1],
        recovery
    )
}

fn gpu_json(status: &GpuStatus, ok: bool) -> String {
    let observation = nullable(status.observation.as_ref().ok().map(|gpu| {
        let offsets = nullable(gpu.offsets.as_ref().ok().map(|snapshot| {
            format!(
                "{{\"pstate_mhz\":{:?},\"minimum_mhz\":{},\"maximum_mhz\":{}}}",
                snapshot.values, snapshot.minimum, snapshot.maximum
            )
        }));
        let error = nullable(gpu.offsets.as_ref().err().map(|error| quote(error)));
        format!(
            "{{\"model\":{},\"driver\":{},\"offset_write_verified\":{},\"offsets\":{offsets},\"offset_error\":{error}}}",
            quote(&gpu.model),
            quote(&gpu.driver), gpu.offset_write_verified
        )
    }));
    let error = nullable(status.observation.as_ref().err().map(|error| quote(error)));
    let recovery = nullable(status.recovery.as_ref().map(|pending| {
        format!(
            concat!(
                "{{\"uuid\":{},\"driver\":{},\"original_mhz\":{},",
                "\"requested_mhz\":{},\"state\":{},\"id\":{}}}"
            ),
            quote(&pending.record.uuid),
            quote(&pending.record.driver),
            pending.record.original,
            pending.record.requested,
            quote(recovery_state(&pending.state)),
            nullable(pending.record.id.as_deref().map(quote))
        )
    }));
    format!(
        concat!(
            "{{\"schema_version\":1,\"kind\":{},\"ok\":{ok},\"uuid\":{},",
            "\"observation\":{observation},\"observation_error\":{error},\"recovery\":{recovery}}}"
        ),
        quote(GPU),
        quote(&status.uuid),
        ok = ok,
        observation = observation,
        error = error,
        recovery = recovery
    )
}

fn cpu_recovery_state(state: &CpuRecoveryState) -> &'static str {
    match state {
        CpuRecoveryState::ReadyToRestore => "ready_to_restore",
        CpuRecoveryState::OriginalAlreadyInactive => "original_already_inactive",
        CpuRecoveryState::OriginalMissing => "original_missing",
    }
}

fn recovery_state(state: &RecoveryState) -> &'static str {
    match state {
        RecoveryState::DifferentDevice => "different_device",
        RecoveryState::DriverChanged => "driver_changed",
        RecoveryState::ReadbackUnavailable => "readback_unavailable",
        RecoveryState::DeviceNotVerified => "device_not_verified",
        RecoveryState::OriginalAlreadyPresent => "original_already_present",
        RecoveryState::OffsetChanged => "offset_changed",
        RecoveryState::OriginalOutsideRange => "original_outside_range",
        RecoveryState::ReadyToRestore => "ready_to_restore",
    }
}

fn nullable(value: Option<String>) -> String {
    value.unwrap_or_else(|| "null".into())
}

fn quote(value: &str) -> String {
    let mut output = String::with_capacity(value.len() + 2);
    output.push('"');
    for ch in value.chars() {
        match ch {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\u{0000}'..='\u{001f}' => write!(output, "\\u{:04x}", ch as u32).unwrap(),
            _ => output.push(ch),
        }
    }
    output.push('"');
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_quotes_paths_and_control_characters() {
        assert_eq!(
            quote("GPU \"A\" C:\\foo\n\t\0 中"),
            r#""GPU \"A\" C:\\foo\u000a\u0009\u0000 中""#
        );
    }

    #[test]
    fn dashboard_nests_probe_cpu_and_gpu() {
        use clockcap::cpu_policy::CpuStatus;
        use clockcap::{Cpu, DashboardReport, NvidiaGpu};
        let report = DashboardReport {
            probe: ProbeReport {
                cpu: Ok(Cpu {
                    name: Some("CPU".into()),
                    sampled_logical_processors: 1,
                    reported_mhz: 3700..=3700,
                    max_turbo_mhz: Some(5300),
                    hottest_core_celsius: Some(55),
                    package_temperature_celsius: Some(58),
                }),
                windows_display_adapters: vec!["Adapter".into()],
                nvidia_gpus: Ok(vec![NvidiaGpu {
                    name: "GPU".into(),
                    uuid: "GPU-00000000-0000-0000-0000-000000000001".into(),
                    driver_version: "610.88".into(),
                    core_mhz: Some(1710),
                    max_core_mhz: Some(1980),
                    memory_mhz: Some(9751),
                    temperature_celsius: Some(39),
                }]),
                amd_gpus: Ok(Vec::new()),
            },
            cpu: Ok(CpuStatus {
                active_scheme: "10000000-0000-0000-0000-000000000000".into(),
                limits: [None, None],
                recovery: None,
            }),
            gpu_uuid: Some("GPU-00000000-0000-0000-0000-000000000001".into()),
            gpu_curve: None,
            gpu: Some(Err("device unavailable".into())),
            amd_gpu: None,
        };
        let gpu = match report.gpu {
            Some(Err(error)) => error_json(GPU, &error),
            _ => unreachable!(),
        };
        let output = format!(
            "{{\"schema_version\":1,\"kind\":\"dashboard\",\"ok\":true,\"gpu_uuid\":{},\"probe\":{},\"cpu\":{},\"gpu\":{gpu}}}",
            quote(report.gpu_uuid.as_deref().unwrap()),
            probe_json(&report.probe),
            cpu_json(report.cpu.as_ref().unwrap())
        );
        assert!(output.contains(r#""kind":"dashboard""#));
        assert!(output.contains(r#""kind":"probe""#));
        assert!(output.contains(r#""kind":"cpu_status""#));
        assert!(output.contains(r#""kind":"gpu_offset_status""#));
        assert!(output.contains(r#""ok":false"#));
    }

    #[test]
    fn cpu_recovery_json_includes_state() {
        use clockcap::cpu_policy::{CpuRecoveryState, CpuRecoveryStatus, CpuStatus};
        let status = CpuStatus {
            active_scheme: "10000000-0000-0000-0000-000000000000".into(),
            limits: [None, None],
            recovery: Some(CpuRecoveryStatus {
                original_scheme: "10000000-0000-0000-0000-000000000000".into(),
                clockcap_scheme: "20000000-0000-0000-0000-000000000000".into(),
                requested_mhz: 2500,
                clockcap_scheme_active: true,
                original_scheme_exists: false,
                state: CpuRecoveryState::OriginalMissing,
            }),
        };
        let output = cpu_json(&status);
        assert!(output.contains(r#""state":"original_missing""#));
        assert!(output.contains(r#""original_scheme_exists":false"#));
    }

    #[test]
    fn retains_recovery_when_gpu_observation_fails() {
        use clockcap::gpu_offset::{PendingRecovery, RecoveryRecord};
        let status = GpuStatus {
            uuid: "GPU-test".into(),
            observation: Err("device unavailable".into()),
            recovery: Some(PendingRecovery {
                record: RecoveryRecord {
                    id: None,
                    uuid: "GPU-test".into(),
                    driver: "610.88".into(),
                    original: -50,
                    requested: -100,
                },
                state: RecoveryState::ReadbackUnavailable,
            }),
        };
        let output = gpu_json(&status, true);
        assert!(output.contains(r#""observation":null"#));
        assert!(output.contains(r#""observation_error":"device unavailable""#));
        assert!(output.contains(r#""state":"readback_unavailable""#));
    }

    #[test]
    fn serializes_amd_gpu_status_and_recovery_state() {
        use clockcap::gpu_amd::{
            AmdClockSnapshot, AmdGpuStatus, AmdObservation, AmdPendingRecovery, AmdRecoveryRecord,
            AmdRecoveryState,
        };
        let status = AmdGpuStatus {
            device_id: "AMD-00000100".into(),
            observation: Ok(AmdObservation {
                model: "AMD Radeon RX 7900 XTX".into(),
                driver: "32.0.12011.1036".into(),
                can_write_clock: true,
                clock: Ok(AmdClockSnapshot {
                    current_max_mhz: 2100,
                    min_limit_mhz: 500,
                    max_limit_mhz: 3000,
                    step_mhz: 5,
                    is_at_factory: false,
                }),
            }),
            recovery: Some(AmdPendingRecovery {
                record: AmdRecoveryRecord {
                    id: "10000000-0000-0000-0000-000000000000".into(),
                    device_id: "AMD-00000100".into(),
                    driver: "32.0.12011.1036".into(),
                    original_mhz: 2500,
                    requested_mhz: 2100,
                },
                state: AmdRecoveryState::ReadyToRestore,
            }),
        };
        let json = amd_gpu_json(&status, amd_gpu_ok(&status));
        assert!(json.contains(r#""kind":"gpu_amd_status""#));
        assert!(json.contains(r#""ok":true"#));
        assert!(json.contains(r#""current_max_mhz":2100"#));
        assert!(json.contains(r#""state":"ready_to_restore""#));
    }
}

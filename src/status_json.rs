use std::fmt::Write;
use std::process::ExitCode;

use clockcap::cpu_policy::CpuStatus;
use clockcap::gpu_offset::{GpuStatus, RecoveryState};

const CPU: &str = "cpu_status";
const GPU: &str = "gpu_offset_status";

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
    let readable = status
        .observation
        .as_ref()
        .is_ok_and(|gpu| gpu.offsets.is_ok());
    let ok = readable || status.recovery.is_some();
    println!("{}", gpu_json(&status, ok));
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn print_error(kind: &str, error: &str) -> ExitCode {
    println!(
        "{{\"schema_version\":1,\"kind\":{},\"ok\":false,\"error\":{}}}",
        quote(kind),
        quote(error)
    );
    ExitCode::FAILURE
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
                "\"requested_mhz\":{},\"clockcap_scheme_active\":{}}}"
            ),
            quote(&record.original_scheme),
            quote(&record.clockcap_scheme),
            record.requested_mhz,
            record.clockcap_scheme_active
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
            "{{\"model\":{},\"driver\":{},\"offsets\":{offsets},\"offset_error\":{error}}}",
            quote(&gpu.model),
            quote(&gpu.driver)
        )
    }));
    let error = nullable(status.observation.as_ref().err().map(|error| quote(error)));
    let recovery = nullable(status.recovery.as_ref().map(|pending| {
        format!(
            concat!(
                "{{\"uuid\":{},\"driver\":{},\"original_mhz\":{},",
                "\"requested_mhz\":{},\"state\":{}}}"
            ),
            quote(&pending.record.uuid),
            quote(&pending.record.driver),
            pending.record.original,
            pending.record.requested,
            quote(recovery_state(&pending.state))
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
    fn retains_recovery_when_gpu_observation_fails() {
        use clockcap::gpu_offset::{PendingRecovery, RecoveryRecord};
        let status = GpuStatus {
            uuid: "GPU-test".into(),
            observation: Err("device unavailable".into()),
            recovery: Some(PendingRecovery {
                record: RecoveryRecord {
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
}

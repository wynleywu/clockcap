//! Recoverable AMD Radeon graphics max-clock hard cap via ADLX.

use std::path::{Path, PathBuf};

use crate::cpu_policy::PowerBackend;
use crate::windows::adlx::AdlxDevice;
pub use crate::windows::adlx::AmdClockSnapshot;
use crate::windows::power::{Guid, WindowsPower};
use crate::windows::recovery::{Journal, read_optional, recovery_path};

const LOCK_NAME: &str = "gpu-amd.lock";

pub(crate) trait AmdClockBackend {
    fn snapshot(&self) -> Result<AmdClockSnapshot, String>;
    fn set_max_clock(&mut self, mhz: i32) -> Result<(), String>;
    fn reset_to_factory(&mut self) -> Result<(), String>;
}

impl AmdClockBackend for AdlxDevice {
    fn snapshot(&self) -> Result<AmdClockSnapshot, String> {
        AdlxDevice::snapshot(self)
    }

    fn set_max_clock(&mut self, mhz: i32) -> Result<(), String> {
        AdlxDevice::set_max_clock(self, mhz)
    }

    fn reset_to_factory(&mut self) -> Result<(), String> {
        AdlxDevice::reset_to_factory(self)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct AmdRecoveryRecord {
    pub id: String,
    pub device_id: String,
    pub driver: String,
    pub original_mhz: i32,
    pub requested_mhz: i32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum AmdRecoveryState {
    DifferentDevice,
    DriverChanged,
    ReadbackUnavailable,
    OriginalAlreadyPresent,
    ClockChanged,
    OriginalOutsideRange,
    ReadyToRestore,
}

#[derive(Debug, PartialEq, Eq)]
pub struct AmdPendingRecovery {
    pub record: AmdRecoveryRecord,
    pub state: AmdRecoveryState,
}

#[derive(Debug, PartialEq, Eq)]
pub struct AmdObservation {
    pub model: String,
    pub driver: String,
    pub can_write_clock: bool,
    pub clock: Result<AmdClockSnapshot, String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct AmdGpuStatus {
    pub device_id: String,
    pub observation: Result<AmdObservation, String>,
    pub recovery: Option<AmdPendingRecovery>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum AmdGpuApplied {
    AlreadyPresent {
        mhz: i32,
    },
    Applied {
        original_mhz: i32,
        verified_mhz: i32,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum AmdGpuRestore {
    NoRecord,
    OriginalAlreadyPresent { mhz: i32 },
    Restored { mhz: i32 },
}

#[derive(Debug, PartialEq, Eq)]
pub enum AmdRecoveryDismissal {
    NoRecord,
    Dismissed(AmdRecoveryRecord),
}

pub fn looks_like_amd_id(id: &str) -> bool {
    validate_id(id).is_ok()
}

fn validate_id(id: &str) -> Result<(), String> {
    let valid = id
        .strip_prefix("AMD-")
        .is_some_and(|hex| hex.len() == 8 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()));
    if valid {
        Ok(())
    } else {
        Err("Expected an AMD GPU ID (AMD-XXXXXXXX) from clockcap probe".into())
    }
}

fn device_record_path(device_id: &str) -> Result<PathBuf, String> {
    recovery_path(&format!(
        "gpu-amd-recovery-{}.txt",
        device_id.to_ascii_lowercase()
    ))
}

fn read_record(path: &Path) -> Result<Option<AmdRecoveryRecord>, String> {
    let Some(contents) = read_optional(path)? else {
        return Ok(None);
    };
    let lines: Vec<_> = contents.lines().collect();
    let ["1", device_id, driver, original, requested, id] = lines.as_slice() else {
        return Err("AMD GPU recovery record has an invalid format".into());
    };
    validate_id(device_id)?;
    let id: Guid = id
        .parse()
        .map_err(|_| "Invalid AMD GPU recovery record ID")?;
    let original_mhz = original
        .parse()
        .map_err(|_| "Invalid original AMD GPU clock in recovery record")?;
    let requested_mhz = requested
        .parse()
        .map_err(|_| "Invalid requested AMD GPU clock in recovery record")?;
    if driver.is_empty() || original_mhz <= 0 || requested_mhz <= 0 || original_mhz == requested_mhz
    {
        return Err("AMD GPU recovery record has invalid values".into());
    }
    Ok(Some(AmdRecoveryRecord {
        id: id.to_string(),
        device_id: (*device_id).into(),
        driver: (*driver).into(),
        original_mhz,
        requested_mhz,
    }))
}

pub fn status(device_id: &str) -> Result<AmdGpuStatus, String> {
    validate_id(device_id)?;
    let observation = match AdlxDevice::open(device_id) {
        Ok(device) => {
            let clock = device.snapshot();
            let can_write_clock = clock.as_ref().is_ok_and(|snap| {
                snap.min_limit_mhz > 0 && snap.max_limit_mhz > snap.min_limit_mhz
            });
            Ok(AmdObservation {
                model: device.model,
                driver: device.driver,
                can_write_clock,
                clock,
            })
        }
        Err(error) => Err(error),
    };
    status_from_observation(device_id, observation)
}

pub(crate) fn status_from_observation(
    device_id: &str,
    observation: Result<AmdObservation, String>,
) -> Result<AmdGpuStatus, String> {
    validate_id(device_id)?;
    let record = read_record(&device_record_path(device_id)?)?;
    let recovery = record.map(|record| AmdPendingRecovery {
        state: classify_recovery(device_id, &record, observation.as_ref().ok()),
        record,
    });
    Ok(AmdGpuStatus {
        device_id: device_id.into(),
        observation,
        recovery,
    })
}

fn classify_recovery(
    device_id: &str,
    record: &AmdRecoveryRecord,
    observation: Option<&AmdObservation>,
) -> AmdRecoveryState {
    if !record.device_id.eq_ignore_ascii_case(device_id) {
        return AmdRecoveryState::DifferentDevice;
    }
    let Some(observation) = observation else {
        return AmdRecoveryState::ReadbackUnavailable;
    };
    if observation.driver != record.driver {
        return AmdRecoveryState::DriverChanged;
    }
    match &observation.clock {
        Ok(current) => clock_state(current, record.original_mhz, record.requested_mhz),
        Err(_) => AmdRecoveryState::ReadbackUnavailable,
    }
}

fn clock_state(current: &AmdClockSnapshot, original: i32, requested: i32) -> AmdRecoveryState {
    if current.current_max_mhz == original && current.is_at_factory {
        AmdRecoveryState::OriginalAlreadyPresent
    } else if current.current_max_mhz != requested {
        AmdRecoveryState::ClockChanged
    } else if !(current.min_limit_mhz..=current.max_limit_mhz).contains(&original) {
        AmdRecoveryState::OriginalOutsideRange
    } else {
        AmdRecoveryState::ReadyToRestore
    }
}

pub fn apply(device_id: &str, requested_mhz: i32) -> Result<AmdGpuApplied, String> {
    validate_id(device_id)?;
    if requested_mhz <= 0 {
        return Err("AMD GPU max clock must be a positive whole number in MHz".into());
    }
    let path = device_record_path(device_id)?;
    let journal = Journal::lock(path.clone(), LOCK_NAME)?;
    if let Some(record) = read_record(&path)? {
        return Err(format!(
            "Restore the pending AMD GPU clock cap first: clockcap gpu amd restore {}",
            record.device_id
        ));
    }
    let mut device = AdlxDevice::open(device_id)?;
    let driver = device.driver.clone();
    apply_clock(&mut device, &journal, device_id, &driver, requested_mhz)
}

fn apply_clock(
    backend: &mut impl AmdClockBackend,
    journal: &Journal,
    device_id: &str,
    driver: &str,
    requested_mhz: i32,
) -> Result<AmdGpuApplied, String> {
    let snapshot = backend.snapshot()?;
    if !snapshot.is_at_factory {
        return Err("Custom AMD GPU tuning detected; ClockCap left the GPU unchanged".into());
    }
    if !(snapshot.min_limit_mhz..=snapshot.max_limit_mhz).contains(&requested_mhz) {
        return Err(format!(
            "Requested AMD GPU max clock is outside {} to {} MHz",
            snapshot.min_limit_mhz, snapshot.max_limit_mhz
        ));
    }
    if snapshot.step_mhz > 1 && (requested_mhz - snapshot.min_limit_mhz) % snapshot.step_mhz != 0 {
        return Err(format!(
            "Requested AMD GPU max clock must align with {} MHz steps from {} MHz",
            snapshot.step_mhz, snapshot.min_limit_mhz
        ));
    }
    let original = snapshot.current_max_mhz;
    if requested_mhz == original {
        return Ok(AmdGpuApplied::AlreadyPresent { mhz: requested_mhz });
    }
    let id = WindowsPower.new_id()?;
    journal.create(&format!(
        "1\n{device_id}\n{driver}\n{original}\n{requested_mhz}\n{id}\n"
    ))?;

    // Re-check before writing hardware; clear the journal if any pre-write check fails.
    let recheck = match backend.snapshot() {
        Ok(snap) => snap,
        Err(error) => {
            journal.clear()?;
            return Err(error);
        }
    };
    if !recheck.is_at_factory || recheck.current_max_mhz != original {
        journal.clear()?;
        return Err("AMD GPU clock or tuning state changed before write".into());
    }

    let result = backend.set_max_clock(requested_mhz).and_then(|()| {
        let verified = backend.snapshot()?;
        if verified.current_max_mhz != requested_mhz {
            return Err(format!(
                "Requested AMD GPU max clock {requested_mhz} MHz was not read back (got {} MHz)",
                verified.current_max_mhz
            ));
        }
        Ok(())
    });
    if let Err(error) = result {
        return match rollback_to_factory(backend, journal, original, requested_mhz) {
            Ok(()) => Err(error),
            Err(restore) => Err(format!("{error}; recovery remains pending: {restore}")),
        };
    }
    Ok(AmdGpuApplied::Applied {
        original_mhz: original,
        verified_mhz: requested_mhz,
    })
}

fn rollback_to_factory(
    backend: &mut impl AmdClockBackend,
    journal: &Journal,
    original: i32,
    requested: i32,
) -> Result<(), String> {
    let current = backend.snapshot()?;
    if current.current_max_mhz == original && current.is_at_factory {
        journal.clear()?;
        return Ok(());
    }
    if current.current_max_mhz != requested {
        return Err(
            "Current AMD GPU max clock changed externally during rollback; the recovery record was kept"
                .into(),
        );
    }
    backend.reset_to_factory()?;
    let verified = backend.snapshot()?;
    if verified.current_max_mhz != original || !verified.is_at_factory {
        return Err("Original AMD GPU factory clock state was not verified".into());
    }
    journal.clear()
}

pub fn restore(device_id: &str) -> Result<AmdGpuRestore, String> {
    restore_matching(device_id, None)
}

pub fn restore_if_record(device_id: &str, record_id: &str) -> Result<AmdGpuRestore, String> {
    let id: Guid = record_id
        .parse()
        .map_err(|_| "Invalid AMD GPU recovery record ID")?;
    restore_matching(device_id, Some(&id.to_string()))
}

fn restore_matching(device_id: &str, expected_id: Option<&str>) -> Result<AmdGpuRestore, String> {
    validate_id(device_id)?;
    let path = device_record_path(device_id)?;
    let journal = Journal::lock(path.clone(), LOCK_NAME)?;
    let Some(record) = confirmed_record(&path, device_id, expected_id)? else {
        return Ok(AmdGpuRestore::NoRecord);
    };
    let mut device = AdlxDevice::open(device_id)?;
    if device.driver != record.driver {
        return Err("The AMD driver changed; the GPU recovery record was kept".into());
    }
    restore_clock(
        &mut device,
        &journal,
        record.original_mhz,
        record.requested_mhz,
    )
}

fn restore_clock(
    backend: &mut impl AmdClockBackend,
    journal: &Journal,
    original: i32,
    requested: i32,
) -> Result<AmdGpuRestore, String> {
    let current = backend.snapshot()?;
    match clock_state(&current, original, requested) {
        AmdRecoveryState::OriginalAlreadyPresent => {
            journal.clear()?;
            return Ok(AmdGpuRestore::OriginalAlreadyPresent { mhz: original });
        }
        AmdRecoveryState::ClockChanged => {
            return Err(
                "Current AMD GPU max clock differs from both saved values; the recovery record was kept"
                    .into(),
            );
        }
        AmdRecoveryState::OriginalOutsideRange => {
            return Err("The saved AMD GPU clock is outside the current driver range".into());
        }
        AmdRecoveryState::ReadyToRestore => {}
        _ => unreachable!(),
    }
    backend.reset_to_factory()?;
    let verified = backend.snapshot()?;
    if verified.current_max_mhz != original || !verified.is_at_factory {
        return Err(
            "The original AMD GPU factory state was not verified; the recovery record was kept"
                .into(),
        );
    }
    journal.clear()?;
    Ok(AmdGpuRestore::Restored { mhz: original })
}

pub fn dismiss_recovery(device_id: &str) -> Result<AmdRecoveryDismissal, String> {
    dismiss_matching(device_id, None)
}

pub fn dismiss_recovery_if_record(
    device_id: &str,
    record_id: &str,
) -> Result<AmdRecoveryDismissal, String> {
    let id: Guid = record_id
        .parse()
        .map_err(|_| "Invalid AMD GPU recovery record ID")?;
    dismiss_matching(device_id, Some(&id.to_string()))
}

fn dismiss_matching(
    device_id: &str,
    expected_id: Option<&str>,
) -> Result<AmdRecoveryDismissal, String> {
    validate_id(device_id)?;
    let path = device_record_path(device_id)?;
    let journal = Journal::lock(path.clone(), LOCK_NAME)?;
    let Some(record) = confirmed_record(&path, device_id, expected_id)? else {
        return Ok(AmdRecoveryDismissal::NoRecord);
    };
    journal.clear()?;
    Ok(AmdRecoveryDismissal::Dismissed(record))
}

fn confirmed_record(
    path: &Path,
    device_id: &str,
    expected_id: Option<&str>,
) -> Result<Option<AmdRecoveryRecord>, String> {
    let record = read_record(path)?;
    if record
        .as_ref()
        .is_some_and(|r| !r.device_id.eq_ignore_ascii_case(device_id))
    {
        return Err("AMD GPU recovery record does not match its device filename".into());
    }
    if expected_id.is_some_and(|id| record.as_ref().map(|r| r.id.as_str()) != Some(id)) {
        return Err("AMD GPU recovery record changed; refresh and confirm again".into());
    }
    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEV_ID: &str = "AMD-00000100";
    const DRIVER: &str = "24.12.1";

    struct MockAmdGpu {
        current_max_mhz: i32,
        factory_mhz: i32,
        is_at_factory: bool,
        fail_write: bool,
        fail_reset: bool,
        fail_snapshot_on_call: Option<usize>,
        snapshot_calls: std::cell::Cell<usize>,
        writes: Vec<i32>,
        resets: usize,
    }

    impl MockAmdGpu {
        fn new(factory_mhz: i32) -> Self {
            Self {
                current_max_mhz: factory_mhz,
                factory_mhz,
                is_at_factory: true,
                fail_write: false,
                fail_reset: false,
                fail_snapshot_on_call: None,
                snapshot_calls: std::cell::Cell::new(0),
                writes: Vec::new(),
                resets: 0,
            }
        }
    }

    impl AmdClockBackend for MockAmdGpu {
        fn snapshot(&self) -> Result<AmdClockSnapshot, String> {
            let count = self.snapshot_calls.get() + 1;
            self.snapshot_calls.set(count);
            if self.fail_snapshot_on_call == Some(count) {
                return Err("Injected snapshot failure".into());
            }
            Ok(AmdClockSnapshot {
                current_max_mhz: self.current_max_mhz,
                min_limit_mhz: 500,
                max_limit_mhz: 3000,
                step_mhz: 5,
                is_at_factory: self.is_at_factory,
            })
        }

        fn set_max_clock(&mut self, mhz: i32) -> Result<(), String> {
            self.writes.push(mhz);
            if self.fail_write {
                return Err("Injected ADLX write error".into());
            }
            self.current_max_mhz = mhz;
            self.is_at_factory = false;
            Ok(())
        }

        fn reset_to_factory(&mut self) -> Result<(), String> {
            self.resets += 1;
            if self.fail_reset {
                return Err("Injected ADLX reset error".into());
            }
            self.current_max_mhz = self.factory_mhz;
            self.is_at_factory = true;
            Ok(())
        }
    }

    fn test_journal() -> Journal {
        let id = WindowsPower.new_id().unwrap();
        Journal::lock(
            std::env::temp_dir()
                .join(format!("clockcap-amd-{id}"))
                .join("gpu-amd-recovery.txt"),
            "amd.lock",
        )
        .unwrap()
    }

    fn cleanup(journal: Journal) {
        let dir = journal.path.parent().unwrap().to_owned();
        drop(journal);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn validates_amd_device_id_format() {
        assert!(looks_like_amd_id("AMD-00000100"));
        assert!(looks_like_amd_id("AMD-deadBEEF"));
        assert!(!looks_like_amd_id(
            "GPU-00000000-0000-0000-0000-000000000001"
        ));
        assert!(!looks_like_amd_id("AMD-123"));
    }

    #[test]
    fn applies_and_restores_amd_max_clock_round_trip() {
        let mut gpu = MockAmdGpu::new(2500);
        let journal = test_journal();
        let applied = apply_clock(&mut gpu, &journal, DEV_ID, DRIVER, 2100).unwrap();
        assert_eq!(
            applied,
            AmdGpuApplied::Applied {
                original_mhz: 2500,
                verified_mhz: 2100
            }
        );
        assert_eq!(gpu.current_max_mhz, 2100);
        assert!(!gpu.is_at_factory);

        let saved = read_record(&journal.path).unwrap().unwrap();
        assert_eq!(saved.original_mhz, 2500);
        assert_eq!(saved.requested_mhz, 2100);

        let restored =
            restore_clock(&mut gpu, &journal, saved.original_mhz, saved.requested_mhz).unwrap();
        assert_eq!(restored, AmdGpuRestore::Restored { mhz: 2500 });
        assert_eq!(gpu.current_max_mhz, 2500);
        assert!(gpu.is_at_factory);
        assert!(read_record(&journal.path).unwrap().is_none());
        cleanup(journal);
    }

    #[test]
    fn blocks_apply_when_custom_amd_tuning_is_active() {
        let mut gpu = MockAmdGpu::new(2500);
        gpu.is_at_factory = false;
        let journal = test_journal();
        let error = apply_clock(&mut gpu, &journal, DEV_ID, DRIVER, 2100).unwrap_err();
        assert!(error.contains("Custom AMD GPU tuning"));
        assert!(gpu.writes.is_empty());
        assert!(read_record(&journal.path).unwrap().is_none());
        cleanup(journal);
    }

    #[test]
    fn preserves_record_when_external_tool_changes_clock() {
        let mut gpu = MockAmdGpu::new(2500);
        let journal = test_journal();
        apply_clock(&mut gpu, &journal, DEV_ID, DRIVER, 2100).unwrap();
        gpu.current_max_mhz = 2300;
        let err = restore_clock(&mut gpu, &journal, 2500, 2100).unwrap_err();
        assert!(err.contains("differs from both saved values"));
        assert!(read_record(&journal.path).unwrap().is_some());
        cleanup(journal);
    }

    #[test]
    fn failed_write_rolls_back_and_clears_record() {
        let mut gpu = MockAmdGpu::new(2500);
        gpu.fail_write = true;
        gpu.fail_reset = true;
        let journal = test_journal();
        assert!(apply_clock(&mut gpu, &journal, DEV_ID, DRIVER, 2100).is_err());
        assert_eq!(gpu.resets, 0);
        assert!(gpu.is_at_factory);
        assert_eq!(gpu.current_max_mhz, 2500);
        assert!(read_record(&journal.path).unwrap().is_none());
        cleanup(journal);
    }

    #[test]
    fn pre_write_snapshot_failure_clears_journal_without_writing_hardware() {
        let mut gpu = MockAmdGpu::new(2500);
        gpu.fail_snapshot_on_call = Some(2);
        let journal = test_journal();
        assert!(apply_clock(&mut gpu, &journal, DEV_ID, DRIVER, 2100).is_err());
        assert!(gpu.writes.is_empty());
        assert!(read_record(&journal.path).unwrap().is_none());
        cleanup(journal);
    }

    #[test]
    fn rejects_unaligned_step_and_mismatched_device_record() {
        let mut gpu = MockAmdGpu::new(2500);
        let journal = test_journal();
        let err = apply_clock(&mut gpu, &journal, DEV_ID, DRIVER, 2103).unwrap_err();
        assert!(err.contains("align with 5 MHz steps"));
        assert!(gpu.writes.is_empty());

        let record_id = WindowsPower.new_id().unwrap().to_string();
        journal
            .create(&format!(
                "1\nAMD-00000200\n{DRIVER}\n2500\n2100\n{record_id}\n"
            ))
            .unwrap();
        let mismatch = confirmed_record(&journal.path, DEV_ID, Some(&record_id)).unwrap_err();
        assert!(mismatch.contains("does not match its device filename"));
        cleanup(journal);
    }

    #[test]
    fn classifies_all_amd_recovery_states() {
        let record = AmdRecoveryRecord {
            id: WindowsPower.new_id().unwrap().to_string(),
            device_id: DEV_ID.into(),
            driver: DRIVER.into(),
            original_mhz: 2500,
            requested_mhz: 2100,
        };
        assert_eq!(
            classify_recovery("AMD-00000200", &record, None),
            AmdRecoveryState::DifferentDevice
        );
        assert_eq!(
            classify_recovery(DEV_ID, &record, None),
            AmdRecoveryState::ReadbackUnavailable
        );
        let mut obs = AmdObservation {
            model: "RX 7900 XTX".into(),
            driver: "25.1.1".into(),
            can_write_clock: true,
            clock: Ok(AmdClockSnapshot {
                current_max_mhz: 2100,
                min_limit_mhz: 500,
                max_limit_mhz: 3000,
                step_mhz: 5,
                is_at_factory: false,
            }),
        };
        assert_eq!(
            classify_recovery(DEV_ID, &record, Some(&obs)),
            AmdRecoveryState::DriverChanged
        );
        obs.driver = DRIVER.into();
        assert_eq!(
            classify_recovery(DEV_ID, &record, Some(&obs)),
            AmdRecoveryState::ReadyToRestore
        );
        obs.clock = Ok(AmdClockSnapshot {
            current_max_mhz: 2500,
            min_limit_mhz: 500,
            max_limit_mhz: 3000,
            step_mhz: 5,
            is_at_factory: true,
        });
        assert_eq!(
            classify_recovery(DEV_ID, &record, Some(&obs)),
            AmdRecoveryState::OriginalAlreadyPresent
        );
    }
}

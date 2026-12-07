//! Recoverable whole-GPU graphics clock offsets gated by runtime capability and curve checks.

use std::path::{Path, PathBuf};

use crate::cpu_policy::PowerBackend;
use crate::windows::nvml::{Device, Nvml, PSTATE_COUNT};
use crate::windows::power::{Guid, WindowsPower};
use crate::windows::recovery::{Journal, read_optional, recovery_path};

const LEGACY_JOURNAL: &str = "gpu-offset-recovery.txt";
const LOCK_NAME: &str = "gpu-offset.lock";

#[derive(Debug, PartialEq, Eq)]
pub struct OffsetSnapshot {
    pub values: [i32; PSTATE_COUNT],
    pub minimum: i32,
    pub maximum: i32,
}

impl OffsetSnapshot {
    fn accepts(&self, value: i32) -> bool {
        (self.minimum..=self.maximum).contains(&value)
    }
}

trait OffsetBackend {
    fn snapshot(&self) -> Result<OffsetSnapshot, String>;
    fn check_curve(&mut self) -> Result<(), String>;
    fn write(&mut self, value: i32) -> Result<(), String>;
}

impl OffsetBackend for Device<'_> {
    fn snapshot(&self) -> Result<OffsetSnapshot, String> {
        let offsets = self.offsets()?;
        Ok(OffsetSnapshot {
            minimum: offsets.iter().map(|entry| entry.min).max().unwrap(),
            maximum: offsets.iter().map(|entry| entry.max).min().unwrap(),
            values: offsets.map(|entry| entry.value),
        })
    }

    fn check_curve(&mut self) -> Result<(), String> {
        crate::windows::gpu_curve::ensure_write_safe(self)
    }

    fn write(&mut self, value: i32) -> Result<(), String> {
        self.set_offset(value)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct RecoveryRecord {
    pub id: Option<String>,
    pub uuid: String,
    pub driver: String,
    pub original: i32,
    pub requested: i32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum RecoveryState {
    DifferentDevice,
    DriverChanged,
    ReadbackUnavailable,
    DeviceNotVerified,
    OriginalAlreadyPresent,
    OffsetChanged,
    OriginalOutsideRange,
    ReadyToRestore,
}

#[derive(Debug, PartialEq, Eq)]
pub struct PendingRecovery {
    pub record: RecoveryRecord,
    pub state: RecoveryState,
}

#[derive(Debug, PartialEq, Eq)]
pub struct GpuObservation {
    pub model: String,
    pub driver: String,
    pub offset_write_verified: bool,
    pub offsets: Result<OffsetSnapshot, String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct GpuStatus {
    pub uuid: String,
    pub observation: Result<GpuObservation, String>,
    pub recovery: Option<PendingRecovery>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum GpuApplied {
    AlreadyPresent {
        mhz: i32,
    },
    Applied {
        original_mhz: i32,
        verified_mhz: i32,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum GpuRestore {
    NoRecord,
    OriginalAlreadyPresent { mhz: i32 },
    Restored { mhz: i32 },
}

#[derive(Debug, PartialEq, Eq)]
pub enum RecoveryDismissal {
    NoRecord,
    Dismissed(RecoveryRecord),
}

fn journal_path() -> Result<PathBuf, String> {
    recovery_path(LEGACY_JOURNAL)
}

fn device_record_path(legacy: &Path, uuid: &str) -> PathBuf {
    legacy.with_file_name(format!(
        "gpu-offset-recovery-{}.txt",
        uuid.to_ascii_lowercase()
    ))
}

fn find_record(legacy: &Path, uuid: &str) -> Result<Option<(PathBuf, RecoveryRecord)>, String> {
    let device_path = device_record_path(legacy, uuid);
    let device_record = read_record(&device_path)?;
    if device_record
        .as_ref()
        .is_some_and(|record| !record.uuid.eq_ignore_ascii_case(uuid))
    {
        return Err("GPU recovery record does not match its device filename".into());
    }
    let legacy_record =
        read_record(legacy)?.filter(|record| record.uuid.eq_ignore_ascii_case(uuid));
    match (device_record, legacy_record) {
        (Some(_), Some(_)) => Err("Two recovery records exist for this GPU; both were kept".into()),
        (Some(record), None) => Ok(Some((device_path, record))),
        (None, Some(record)) => Ok(Some((legacy.to_owned(), record))),
        (None, None) => Ok(None),
    }
}

pub fn looks_like_uuid(uuid: &str) -> bool {
    validate_uuid(uuid).is_ok()
}

fn validate_uuid(uuid: &str) -> Result<(), String> {
    let valid = uuid.strip_prefix("GPU-").is_some_and(|id| {
        id.len() == 36
            && id.bytes().enumerate().all(|(index, byte)| match index {
                8 | 13 | 18 | 23 => byte == b'-',
                _ => byte.is_ascii_hexdigit(),
            })
    });
    if valid {
        Ok(())
    } else {
        Err("Expected a GPU UUID from clockcap probe".into())
    }
}

fn offset_write_capable(can_write: bool, offsets: &Result<OffsetSnapshot, String>) -> bool {
    can_write && offsets.as_ref().is_ok_and(|snapshot| snapshot.minimum < 0)
}

fn read_record(path: &Path) -> Result<Option<RecoveryRecord>, String> {
    let Some(contents) = read_optional(path)? else {
        return Ok(None);
    };
    let lines: Vec<_> = contents.lines().collect();
    let (id, uuid, driver, original, requested) = match lines.as_slice() {
        ["1", uuid, driver, original, requested] => (None, uuid, driver, original, requested),
        ["2", uuid, driver, original, requested, id] => {
            let id: Guid = id.parse().map_err(|_| "Invalid GPU recovery record ID")?;
            (Some(id.to_string()), uuid, driver, original, requested)
        }
        _ => return Err("GPU offset recovery record has an invalid format".into()),
    };
    validate_uuid(uuid)?;
    let original = original
        .parse()
        .map_err(|_| "Invalid original GPU offset in recovery record")?;
    let requested = requested
        .parse()
        .map_err(|_| "Invalid requested GPU offset in recovery record")?;
    if driver.is_empty() || requested >= 0 || original == requested {
        return Err("GPU offset recovery record has invalid values".into());
    }
    Ok(Some(RecoveryRecord {
        id,
        uuid: (*uuid).into(),
        driver: (*driver).into(),
        original,
        requested,
    }))
}

/// Reads the offset state and any pending recovery without writing driver settings.
pub fn status(uuid: &str) -> Result<GpuStatus, String> {
    validate_uuid(uuid)?;
    match Nvml::open() {
        Ok(nvml) => status_on(&nvml, uuid),
        Err(error) => status_from_parts(uuid, Err(error)),
    }
}

pub(crate) fn status_on(nvml: &Nvml, uuid: &str) -> Result<GpuStatus, String> {
    validate_uuid(uuid)?;
    status_from_parts(uuid, observe_on(nvml, uuid))
}

fn status_from_parts(
    uuid: &str,
    observation: Result<GpuObservation, String>,
) -> Result<GpuStatus, String> {
    let record = find_record(&journal_path()?, uuid)?.map(|(_, record)| record);
    let recovery = record.map(|record| PendingRecovery {
        state: recovery_state(uuid, &record, observation.as_ref().ok()),
        record,
    });
    Ok(GpuStatus {
        uuid: uuid.into(),
        observation,
        recovery,
    })
}

fn observe_on(nvml: &Nvml, uuid: &str) -> Result<GpuObservation, String> {
    let driver = nvml.driver_version()?;
    let device = nvml.device(uuid)?;
    let model = device.name()?;
    let offsets = device.snapshot();
    let offset_write_verified = offset_write_capable(nvml.can_write_offsets(), &offsets);
    Ok(GpuObservation {
        model,
        driver,
        offset_write_verified,
        offsets,
    })
}

fn recovery_state(
    uuid: &str,
    record: &RecoveryRecord,
    observation: Option<&GpuObservation>,
) -> RecoveryState {
    if !record.uuid.eq_ignore_ascii_case(uuid) {
        return RecoveryState::DifferentDevice;
    }
    let Some(observation) = observation else {
        return RecoveryState::ReadbackUnavailable;
    };
    if observation.driver != record.driver {
        return RecoveryState::DriverChanged;
    }
    match &observation.offsets {
        Ok(current) => {
            let state = offset_state(current, record.original, record.requested);
            if state == RecoveryState::ReadyToRestore && !observation.offset_write_verified {
                RecoveryState::DeviceNotVerified
            } else {
                state
            }
        }
        Err(_) => RecoveryState::ReadbackUnavailable,
    }
}

fn offset_state(current: &OffsetSnapshot, original: i32, requested: i32) -> RecoveryState {
    if current.values == [original; PSTATE_COUNT] {
        RecoveryState::OriginalAlreadyPresent
    } else if current.values != [requested; PSTATE_COUNT] {
        RecoveryState::OffsetChanged
    } else if !current.accepts(original) {
        RecoveryState::OriginalOutsideRange
    } else {
        RecoveryState::ReadyToRestore
    }
}

/// Applies a negative curve offset after saving its original uniform value.
pub fn apply(uuid: &str, requested: i32) -> Result<GpuApplied, String> {
    validate_uuid(uuid)?;
    if requested >= 0 {
        return Err("GPU offset must be a negative whole number in MHz".into());
    }
    let legacy = journal_path()?;
    let journal = Journal::lock(device_record_path(&legacy, uuid), LOCK_NAME)?;
    if let Some((_, record)) = find_record(&legacy, uuid)? {
        return Err(format!(
            "Restore the pending GPU offset first: clockcap gpu offset restore {}",
            record.uuid
        ));
    }
    let nvml = Nvml::open()?;
    let driver = nvml.driver_version()?;
    let mut device = nvml.device(uuid)?;
    if !nvml.can_write_offsets() {
        return Err("NVML does not export nvmlDeviceSetClockOffsets".into());
    }
    apply_offset(&mut device, &journal, uuid, &driver, requested)
}

fn apply_offset(
    backend: &mut impl OffsetBackend,
    journal: &Journal,
    uuid: &str,
    driver: &str,
    requested: i32,
) -> Result<GpuApplied, String> {
    let snapshot = backend.snapshot()?;
    let original = snapshot.values[0];
    if snapshot.values != [original; PSTATE_COUNT] {
        return Err(
            "GPU P-state offsets differ; whole-GPU restoration cannot be guaranteed".into(),
        );
    }
    if !snapshot.accepts(requested) || !snapshot.accepts(original) {
        return Err(format!(
            "Requested or original GPU offset is outside {} to {} MHz",
            snapshot.minimum, snapshot.maximum
        ));
    }
    if original == requested {
        return Ok(GpuApplied::AlreadyPresent { mhz: requested });
    }
    backend.check_curve()?;
    let id = WindowsPower.new_id()?;
    journal.create(&format!(
        "2\n{uuid}\n{driver}\n{original}\n{requested}\n{id}\n"
    ))?;
    if let Err(error) = confirm_gpu_write(backend, original, requested) {
        journal.clear()?;
        return Err(error);
    }

    let result = backend.write(requested).and_then(|()| {
        if backend.snapshot()?.values != [requested; PSTATE_COUNT] {
            return Err("The requested offset was not read back across P0–P15".into());
        }
        Ok(())
    });
    if let Err(error) = result {
        return match restore_offset(backend, journal, original, requested) {
            Ok(_) => Err(error),
            Err(restore) => Err(format!("{error}; recovery remains pending: {restore}")),
        };
    }
    Ok(GpuApplied::Applied {
        original_mhz: original,
        verified_mhz: requested,
    })
}

/// Restores the exact offset saved before application when the current value is still owned.
pub fn restore(uuid: &str) -> Result<GpuRestore, String> {
    restore_matching(uuid, None)
}

/// Restores only the record that the caller displayed.
pub fn restore_if_record(uuid: &str, record_id: &str) -> Result<GpuRestore, String> {
    let id: Guid = record_id
        .parse()
        .map_err(|_| "Invalid GPU recovery record ID")?;
    restore_matching(uuid, Some(&id.to_string()))
}

fn restore_matching(uuid: &str, expected_id: Option<&str>) -> Result<GpuRestore, String> {
    validate_uuid(uuid)?;
    let legacy = journal_path()?;
    let mut journal = Journal::lock(device_record_path(&legacy, uuid), LOCK_NAME)?;
    let Some((path, record)) = confirmed_record(&legacy, uuid, expected_id)? else {
        return Ok(GpuRestore::NoRecord);
    };
    journal.path = path;
    let nvml = Nvml::open()?;
    let driver = nvml.driver_version()?;
    if driver != record.driver {
        return Err("The NVIDIA driver changed; the GPU offset recovery record was kept".into());
    }
    let mut device = nvml.device(uuid)?;
    restore_offset(&mut device, &journal, record.original, record.requested)
}

/// Ends the matching recovery record without opening NVML or writing hardware.
pub fn dismiss_recovery(uuid: &str) -> Result<RecoveryDismissal, String> {
    dismiss(uuid, None)
}

/// Clears only the record that the caller displayed and confirmed.
pub fn dismiss_recovery_if_record(
    uuid: &str,
    record_id: &str,
) -> Result<RecoveryDismissal, String> {
    let id: Guid = record_id
        .parse()
        .map_err(|_| "Invalid GPU recovery record ID")?;
    dismiss(uuid, Some(&id.to_string()))
}

fn dismiss(uuid: &str, expected_id: Option<&str>) -> Result<RecoveryDismissal, String> {
    validate_uuid(uuid)?;
    let legacy = journal_path()?;
    let mut journal = Journal::lock(device_record_path(&legacy, uuid), LOCK_NAME)?;
    dismiss_record(&mut journal, &legacy, uuid, expected_id)
}

fn dismiss_record(
    journal: &mut Journal,
    legacy: &Path,
    uuid: &str,
    expected_id: Option<&str>,
) -> Result<RecoveryDismissal, String> {
    let Some((path, record)) = confirmed_record(legacy, uuid, expected_id)? else {
        return Ok(RecoveryDismissal::NoRecord);
    };
    journal.path = path;
    journal.clear()?;
    Ok(RecoveryDismissal::Dismissed(record))
}

fn confirmed_record(
    legacy: &Path,
    uuid: &str,
    expected_id: Option<&str>,
) -> Result<Option<(PathBuf, RecoveryRecord)>, String> {
    let record = find_record(legacy, uuid)?;
    if expected_id
        .is_some_and(|id| record.as_ref().and_then(|(_, record)| record.id.as_deref()) != Some(id))
    {
        return Err("GPU recovery record changed; refresh and confirm again".into());
    }
    Ok(record)
}

fn restore_offset(
    backend: &mut impl OffsetBackend,
    journal: &Journal,
    original: i32,
    requested: i32,
) -> Result<GpuRestore, String> {
    let current = backend.snapshot()?;
    match offset_state(&current, original, requested) {
        RecoveryState::OriginalAlreadyPresent => {
            journal.clear()?;
            return Ok(GpuRestore::OriginalAlreadyPresent { mhz: original });
        }
        RecoveryState::OffsetChanged => {
            return Err(
                "Current GPU offsets differ from both saved values; the recovery record was kept"
                    .into(),
            );
        }
        RecoveryState::OriginalOutsideRange => {
            return Err("The saved GPU offset is outside the current driver range".into());
        }
        RecoveryState::ReadyToRestore => {}
        _ => unreachable!("offset_state only compares the observed offsets"),
    }
    confirm_gpu_write(backend, requested, original)?;
    backend.write(original)?;
    if backend.snapshot()?.values != [original; PSTATE_COUNT] {
        return Err(
            "The original GPU offset was not verified; the recovery record was kept".into(),
        );
    }
    journal.clear()?;
    Ok(GpuRestore::Restored { mhz: original })
}

fn confirm_gpu_write(
    backend: &mut impl OffsetBackend,
    expected: i32,
    target: i32,
) -> Result<(), String> {
    backend.check_curve()?;
    let current = backend.snapshot()?;
    if current.values != [expected; PSTATE_COUNT] || !current.accepts(target) {
        return Err("GPU offsets or limits changed before write".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpu_policy::PowerBackend;
    use crate::windows::power::WindowsPower;

    const MODEL: &str = "NVIDIA GeForce RTX 3090";
    const DRIVER: &str = "610.88";
    const UUID: &str = "GPU-00000000-0000-0000-0000-000000000001";

    struct MockGpu {
        values: [i32; PSTATE_COUNT],
        writes: Vec<i32>,
        fail: bool,
        change_on_curve_check: Option<(usize, i32)>,
    }

    impl MockGpu {
        fn new(value: i32) -> Self {
            Self {
                values: [value; PSTATE_COUNT],
                writes: Vec::new(),
                fail: false,
                change_on_curve_check: None,
            }
        }
    }

    impl OffsetBackend for MockGpu {
        fn check_curve(&mut self) -> Result<(), String> {
            if let Some((remaining, value)) = self.change_on_curve_check.take() {
                if remaining == 1 {
                    self.values.fill(value);
                } else {
                    self.change_on_curve_check = Some((remaining - 1, value));
                }
            }
            Ok(())
        }

        fn snapshot(&self) -> Result<OffsetSnapshot, String> {
            Ok(OffsetSnapshot {
                values: self.values,
                minimum: -1000,
                maximum: 1000,
            })
        }

        fn write(&mut self, value: i32) -> Result<(), String> {
            self.writes.push(value);
            if self.fail {
                return Err("Injected permission error".into());
            }
            self.values.fill(value);
            Ok(())
        }
    }

    fn test_journal() -> Journal {
        let id = WindowsPower.new_id().unwrap();
        Journal::lock(
            std::env::temp_dir()
                .join(format!("clockcap-gpu-{id}"))
                .join(LEGACY_JOURNAL),
            "gpu.lock",
        )
        .unwrap()
    }

    fn cleanup(journal: Journal) {
        let dir = journal.path.parent().unwrap().to_owned();
        drop(journal);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn apply_does_not_rollback_an_external_change_to_the_requested_offset() {
        let journal = test_journal();
        let mut gpu = MockGpu::new(0);
        gpu.change_on_curve_check = Some((2, -100));
        let error = apply_offset(&mut gpu, &journal, UUID, "610.88", -100).unwrap_err();
        assert!(error.contains("changed before write"));
        assert!(gpu.writes.is_empty());
        assert!(!journal.path.exists());
        cleanup(journal);
    }

    #[test]
    fn restore_keeps_the_record_when_offsets_change_during_curve_check() {
        let journal = test_journal();
        let mut gpu = MockGpu::new(0);
        apply_offset(&mut gpu, &journal, UUID, "610.88", -100).unwrap();
        gpu.change_on_curve_check = Some((1, -50));
        let error = restore_offset(&mut gpu, &journal, 0, -100).unwrap_err();
        assert!(error.contains("changed before write"));
        assert_eq!(gpu.writes, [-100]);
        assert!(journal.path.exists());
        cleanup(journal);
    }

    #[test]
    fn restores_nonzero_offset_from_the_persisted_record() {
        let mut gpu = MockGpu::new(-50);
        let mut journal = test_journal();
        apply_offset(&mut gpu, &journal, UUID, DRIVER, -100).unwrap();
        let path = journal.path.clone();
        drop(journal);
        journal = Journal::lock(path, "gpu.lock").unwrap();
        let saved = read_record(&journal.path).unwrap().unwrap();
        assert_eq!((&*saved.uuid, &*saved.driver), (UUID, DRIVER));
        restore_offset(&mut gpu, &journal, saved.original, saved.requested).unwrap();
        assert_eq!(gpu.writes, [-100, -50]);
        assert_eq!(gpu.values, [-50; PSTATE_COUNT]);
        assert!(read_record(&journal.path).unwrap().is_none());
        cleanup(journal);
    }

    #[test]
    fn mixed_original_offsets_are_rejected_before_writing() {
        let mut gpu = MockGpu::new(0);
        gpu.values[2] = -50;
        let journal = test_journal();
        assert!(apply_offset(&mut gpu, &journal, UUID, DRIVER, -100).is_err());
        assert!(gpu.writes.is_empty());
        assert!(read_record(&journal.path).unwrap().is_none());
        cleanup(journal);
    }

    #[test]
    fn an_external_edit_is_preserved_with_the_record() {
        let mut gpu = MockGpu::new(-50);
        let journal = test_journal();
        apply_offset(&mut gpu, &journal, UUID, DRIVER, -100).unwrap();
        gpu.values.fill(-75);
        assert!(restore_offset(&mut gpu, &journal, -50, -100).is_err());
        assert_eq!(gpu.writes, [-100]);
        assert!(read_record(&journal.path).unwrap().is_some());
        cleanup(journal);
    }

    #[test]
    fn driver_reload_conflict_keeps_the_record_until_explicitly_dismissed() {
        let mut gpu = MockGpu::new(-50);
        let mut journal = test_journal();
        let legacy = journal.path.clone();
        apply_offset(&mut gpu, &journal, UUID, DRIVER, -100).unwrap();
        gpu.values.fill(0);
        let saved = read_record(&journal.path).unwrap().unwrap();
        let observation = GpuObservation {
            model: MODEL.into(),
            driver: DRIVER.into(),
            offset_write_verified: true,
            offsets: gpu.snapshot(),
        };
        assert_eq!(
            recovery_state(UUID, &saved, Some(&observation)),
            RecoveryState::OffsetChanged
        );
        assert!(restore_offset(&mut gpu, &journal, saved.original, saved.requested).is_err());
        let other = "GPU-00000000-0000-0000-0000-000000000002";
        assert_eq!(
            dismiss_record(&mut journal, &legacy, other, None).unwrap(),
            RecoveryDismissal::NoRecord
        );
        assert_eq!(read_record(&journal.path).unwrap(), Some(saved));
        assert!(matches!(
            dismiss_record(&mut journal, &legacy, UUID, None).unwrap(),
            RecoveryDismissal::Dismissed(_)
        ));
        assert_eq!(gpu.values, [0; PSTATE_COUNT]);
        assert_eq!(gpu.writes, [-100]);
        assert!(read_record(&journal.path).unwrap().is_none());
        cleanup(journal);
    }

    #[test]
    fn device_records_are_isolated_and_legacy_record_stays_readable() {
        let mut journal = test_journal();
        let legacy = journal.path.clone();
        let second = "GPU-00000000-0000-0000-0000-00000000000A";
        let device_path = device_record_path(&legacy, second);
        assert_eq!(
            device_path,
            device_record_path(&legacy, &second.to_ascii_lowercase())
        );
        let legacy_contents = format!("1\n{UUID}\n{DRIVER}\n-50\n-100\n");
        journal.create(&legacy_contents).unwrap();
        assert!(find_record(&legacy, second).unwrap().is_none());
        journal.path = device_path.clone();
        journal
            .create(&format!("1\n{second}\n{DRIVER}\n-25\n-75\n"))
            .unwrap();
        assert_eq!(find_record(&legacy, UUID).unwrap().unwrap().0, legacy);
        assert_eq!(
            find_record(&legacy, second).unwrap().unwrap().0,
            device_path
        );
        assert!(matches!(
            dismiss_record(&mut journal, &legacy, second, None).unwrap(),
            RecoveryDismissal::Dismissed(_)
        ));
        assert!(!device_path.exists());
        assert_eq!(std::fs::read_to_string(&legacy).unwrap(), legacy_contents);
        cleanup(journal);
    }

    #[test]
    fn refuses_to_choose_between_two_records_for_the_same_device() {
        let mut journal = test_journal();
        let legacy = journal.path.clone();
        let contents = format!("1\n{UUID}\n{DRIVER}\n-50\n-100\n");
        journal.create(&contents).unwrap();
        journal.path = device_record_path(&legacy, UUID);
        journal.create(&contents).unwrap();
        assert!(dismiss_record(&mut journal, &legacy, UUID, None).is_err());
        assert!(journal.path.exists());
        assert!(legacy.exists());
        cleanup(journal);
    }

    #[test]
    fn stale_confirmation_keeps_replaced_record_even_when_offsets_match() {
        let mut journal = test_journal();
        let legacy = journal.path.clone();
        journal.path = device_record_path(&legacy, UUID);
        let updated_id = WindowsPower.new_id().unwrap().to_string();
        journal
            .create(&format!("2\n{UUID}\n{DRIVER}\n-50\n-100\n{updated_id}\n"))
            .unwrap();
        let stale = WindowsPower.new_id().unwrap().to_string();
        assert!(dismiss_record(&mut journal, &legacy, UUID, Some(&stale)).is_err());
        assert!(confirmed_record(&legacy, UUID, Some(&stale)).is_err());
        assert_eq!(
            read_record(&journal.path).unwrap().unwrap().id.as_deref(),
            Some(updated_id.as_str())
        );
        assert!(matches!(
            dismiss_record(&mut journal, &legacy, UUID, Some(&updated_id)).unwrap(),
            RecoveryDismissal::Dismissed(_)
        ));
        cleanup(journal);
    }

    #[test]
    fn classifies_driver_version_changes_and_missing_readback() {
        let saved = RecoveryRecord {
            id: None,
            uuid: UUID.into(),
            driver: DRIVER.into(),
            original: -50,
            requested: -100,
        };
        let mut observation = GpuObservation {
            model: MODEL.into(),
            driver: "611.00".into(),
            offset_write_verified: true,
            offsets: Err("unavailable".into()),
        };
        assert_eq!(
            recovery_state(UUID, &saved, Some(&observation)),
            RecoveryState::DriverChanged
        );
        observation.driver = DRIVER.into();
        assert_eq!(
            recovery_state(UUID, &saved, Some(&observation)),
            RecoveryState::ReadbackUnavailable
        );
        observation.offsets = MockGpu::new(-100).snapshot();
        assert_eq!(
            recovery_state(UUID, &saved, Some(&observation)),
            RecoveryState::ReadyToRestore
        );
        observation.offsets = MockGpu::new(-50).snapshot();
        assert_eq!(
            recovery_state(UUID, &saved, Some(&observation)),
            RecoveryState::OriginalAlreadyPresent
        );
    }

    #[test]
    fn verified_gpu_without_setter_can_finish_recovery_when_original_is_present() {
        let journal = test_journal();
        journal
            .create(&format!("1\n{UUID}\n{DRIVER}\n-50\n-100\n"))
            .unwrap();
        let saved = read_record(&journal.path).unwrap().unwrap();
        let mut gpu = MockGpu::new(-50);
        gpu.fail = true;
        let mut observation = GpuObservation {
            model: MODEL.into(),
            driver: DRIVER.into(),
            offset_write_verified: false,
            offsets: gpu.snapshot(),
        };
        assert_eq!(
            recovery_state(UUID, &saved, Some(&observation)),
            RecoveryState::OriginalAlreadyPresent
        );
        observation.offsets = MockGpu::new(-100).snapshot();
        assert_eq!(
            recovery_state(UUID, &saved, Some(&observation)),
            RecoveryState::DeviceNotVerified
        );
        assert_eq!(
            restore_offset(&mut gpu, &journal, saved.original, saved.requested).unwrap(),
            GpuRestore::OriginalAlreadyPresent { mhz: -50 }
        );
        assert!(gpu.writes.is_empty());
        assert!(read_record(&journal.path).unwrap().is_none());
        cleanup(journal);
    }

    #[test]
    fn runtime_capability_probe_accepts_other_nvidia_models_with_negative_range() {
        let valid = MockGpu::new(0).snapshot();
        assert!(offset_write_capable(true, &valid));
        assert!(!offset_write_capable(false, &valid));

        let non_negative = Ok(OffsetSnapshot {
            values: [0; PSTATE_COUNT],
            minimum: 0,
            maximum: 500,
        });
        assert!(!offset_write_capable(true, &non_negative));
        assert!(!offset_write_capable(true, &Err("readback failed".into())));

        let saved = RecoveryRecord {
            id: None,
            uuid: UUID.into(),
            driver: "572.83".into(),
            original: 0,
            requested: -150,
        };
        let observation = GpuObservation {
            model: "NVIDIA GeForce RTX 4080".into(),
            driver: "572.83".into(),
            offset_write_verified: true,
            offsets: MockGpu::new(-150).snapshot(),
        };
        assert_eq!(
            recovery_state(UUID, &saved, Some(&observation)),
            RecoveryState::ReadyToRestore
        );
    }

    #[test]
    fn a_rejected_write_with_original_values_leaves_no_pending_recovery() {
        let mut gpu = MockGpu::new(-50);
        gpu.fail = true;
        let journal = test_journal();
        assert!(apply_offset(&mut gpu, &journal, UUID, DRIVER, -100).is_err());
        assert_eq!(gpu.values, [-50; PSTATE_COUNT]);
        assert!(read_record(&journal.path).unwrap().is_none());
        cleanup(journal);
    }
}

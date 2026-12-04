//! Recoverable whole-GPU graphics clock offsets for verified GPU/driver pairs.

use std::path::{Path, PathBuf};

use crate::windows::nvml::{Device, Nvml, PSTATE_COUNT};
use crate::windows::recovery::{Journal, read_optional, recovery_path};

const MODEL: &str = "NVIDIA GeForce RTX 3090";
const DRIVER: &str = "610.88";
const JOURNAL: &str = "gpu-offset-recovery.txt";

struct Snapshot {
    values: [i32; PSTATE_COUNT],
    minimum: i32,
    maximum: i32,
}

impl Snapshot {
    fn accepts(&self, value: i32) -> bool {
        (self.minimum..=self.maximum).contains(&value)
    }
}

trait OffsetBackend {
    fn snapshot(&self) -> Result<Snapshot, String>;
    fn write(&mut self, value: i32) -> Result<(), String>;
}

impl OffsetBackend for Device<'_> {
    fn snapshot(&self) -> Result<Snapshot, String> {
        let offsets = self.offsets()?;
        Ok(Snapshot {
            minimum: offsets.iter().map(|entry| entry.min).max().unwrap(),
            maximum: offsets.iter().map(|entry| entry.max).min().unwrap(),
            values: offsets.map(|entry| entry.value),
        })
    }

    fn write(&mut self, value: i32) -> Result<(), String> {
        self.set_offset(value)
    }
}

struct Recovery {
    uuid: String,
    driver: String,
    original: i32,
    requested: i32,
}

fn journal_path() -> Result<PathBuf, String> {
    recovery_path(JOURNAL)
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

fn eligible_device<'a>(nvml: &'a Nvml, uuid: &str, driver: &str) -> Result<Device<'a>, String> {
    let device = nvml.device(uuid)?;
    let model = device.name()?;
    if model != MODEL || driver != DRIVER {
        return Err(format!(
            "GPU offset control is not verified for {model}, driver {driver}"
        ));
    }
    Ok(device)
}

fn read_record(path: &Path) -> Result<Option<Recovery>, String> {
    let Some(contents) = read_optional(path)? else {
        return Ok(None);
    };
    let lines: Vec<_> = contents.lines().collect();
    let ["1", uuid, driver, original, requested] = lines.as_slice() else {
        return Err("GPU offset recovery record has an invalid format".into());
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
    Ok(Some(Recovery {
        uuid: (*uuid).into(),
        driver: (*driver).into(),
        original,
        requested,
    }))
}

/// Reads the offset state and any pending recovery without writing driver settings.
pub fn status(uuid: &str) -> Result<String, String> {
    validate_uuid(uuid)?;
    let nvml = Nvml::open()?;
    let driver = nvml.driver_version()?;
    let device = eligible_device(&nvml, uuid, &driver)?;
    let snapshot = device.snapshot()?;
    let values = snapshot.values;
    let report = if values == [values[0]; PSTATE_COUNT] {
        format!("GRAPHICS offset P0–P15: {} MHz", values[0])
    } else {
        format!("GRAPHICS offsets P0–P15 (MHz): {values:?}")
    };
    let mut output = format!(
        "{MODEL} (driver {driver})\n{report}\nDriver offset range: {} to {} MHz",
        snapshot.minimum, snapshot.maximum
    );
    if let Some(recovery) = read_record(&journal_path()?)? {
        output.push_str(&format!(
            "\nPending recovery for {} ({} -> {} MHz)",
            recovery.uuid, recovery.original, recovery.requested
        ));
    }
    Ok(output)
}

/// Applies a negative curve offset after saving its original uniform value.
pub fn apply(uuid: &str, requested: i32) -> Result<String, String> {
    validate_uuid(uuid)?;
    if requested >= 0 {
        return Err("GPU offset must be a negative whole number in MHz".into());
    }
    let journal = Journal::lock(journal_path()?, "gpu-offset.lock")?;
    if let Some(record) = read_record(&journal.path)? {
        return Err(format!(
            "Restore the pending GPU offset first: clockcap gpu offset restore {}",
            record.uuid
        ));
    }
    let nvml = Nvml::open()?;
    let driver = nvml.driver_version()?;
    let mut device = eligible_device(&nvml, uuid, &driver)?;
    apply_offset(&mut device, &journal, uuid, &driver, requested)
}

fn apply_offset(
    backend: &mut impl OffsetBackend,
    journal: &Journal,
    uuid: &str,
    driver: &str,
    requested: i32,
) -> Result<String, String> {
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
        return Ok(format!(
            "GRAPHICS offset already reads {requested} MHz across P0–P15"
        ));
    }
    journal.create(&format!("1\n{uuid}\n{driver}\n{original}\n{requested}\n"))?;
    match backend.snapshot() {
        Ok(current) if current.values == snapshot.values => {}
        state => {
            journal.clear()?;
            return Err(state
                .err()
                .unwrap_or_else(|| "GPU offset changed before apply".into()));
        }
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
    Ok(format!(
        "GRAPHICS offset applied and verified on P0–P15: {requested} MHz\nSaved original offset: {original} MHz"
    ))
}

/// Restores the exact offset saved before application when the current value is still owned.
pub fn restore(uuid: &str) -> Result<String, String> {
    validate_uuid(uuid)?;
    let journal = Journal::lock(journal_path()?, "gpu-offset.lock")?;
    let Some(record) = read_record(&journal.path)? else {
        return Ok("No ClockCap GPU offset recovery record".into());
    };
    if !record.uuid.eq_ignore_ascii_case(uuid) {
        return Err("The requested GPU does not match the recovery UUID".into());
    }
    let nvml = Nvml::open()?;
    let driver = nvml.driver_version()?;
    if driver != record.driver {
        return Err("The NVIDIA driver changed; the GPU offset recovery record was kept".into());
    }
    let mut device = eligible_device(&nvml, uuid, &driver)?;
    restore_offset(&mut device, &journal, record.original, record.requested)
}

fn restore_offset(
    backend: &mut impl OffsetBackend,
    journal: &Journal,
    original: i32,
    requested: i32,
) -> Result<String, String> {
    let current = backend.snapshot()?;
    if current.values == [original; PSTATE_COUNT] {
        journal.clear()?;
        return Ok(format!(
            "Original GPU offset is already present: {original} MHz"
        ));
    }
    if current.values != [requested; PSTATE_COUNT] {
        return Err("The GPU offset changed outside ClockCap; the recovery record was kept".into());
    }
    if !current.accepts(original) {
        return Err("The saved GPU offset is outside the current driver range".into());
    }
    backend.write(original)?;
    if backend.snapshot()?.values != [original; PSTATE_COUNT] {
        return Err(
            "The original GPU offset was not verified; the recovery record was kept".into(),
        );
    }
    journal.clear()?;
    Ok(format!(
        "Restored the original GRAPHICS offset on P0–P15: {original} MHz"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpu_policy::PowerBackend;
    use crate::windows::power::WindowsPower;

    const UUID: &str = "GPU-00000000-0000-0000-0000-000000000001";

    struct MockGpu {
        values: [i32; PSTATE_COUNT],
        writes: Vec<i32>,
        fail: bool,
    }

    impl MockGpu {
        fn new(value: i32) -> Self {
            Self {
                values: [value; PSTATE_COUNT],
                writes: Vec::new(),
                fail: false,
            }
        }
    }

    impl OffsetBackend for MockGpu {
        fn snapshot(&self) -> Result<Snapshot, String> {
            Ok(Snapshot {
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
                .join(JOURNAL),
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

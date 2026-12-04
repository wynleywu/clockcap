//! CPU policy operations using a recoverable, dedicated Windows power scheme.

use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use crate::windows::power::{Guid, WindowsPower};
use crate::windows::recovery::{Journal, read_optional};

const CPU_MHZ: RangeInclusive<u32> = 100..=64000;

pub(crate) type Limits = [Option<[u32; 2]>; 2];

#[derive(Debug, PartialEq, Eq)]
pub struct FrequencyClassLimit {
    pub ac_mhz: u32,
    pub dc_mhz: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum CpuRecoveryState {
    ReadyToRestore,
    OriginalAlreadyInactive,
    OriginalMissing,
}

#[derive(Debug, PartialEq, Eq)]
pub struct CpuRecoveryStatus {
    pub original_scheme: String,
    pub clockcap_scheme: String,
    pub requested_mhz: u32,
    pub clockcap_scheme_active: bool,
    pub original_scheme_exists: bool,
    pub state: CpuRecoveryState,
}

#[derive(Debug, PartialEq, Eq)]
pub struct CpuStatus {
    pub active_scheme: String,
    pub limits: [Option<FrequencyClassLimit>; 2],
    pub recovery: Option<CpuRecoveryStatus>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct PercentageRequest {
    pub percent: u32,
    pub base_mhz: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct CpuApplied {
    pub requested_mhz: u32,
    pub percentage: Option<PercentageRequest>,
    pub verified_limits: [Option<FrequencyClassLimit>; 2],
}

#[derive(Debug, PartialEq, Eq)]
pub enum CpuRestore {
    NoRecord,
    OriginalSchemeRestored,
    CurrentSchemeKept,
}

pub(crate) trait PowerBackend {
    fn new_id(&self) -> Result<Guid, String>;
    fn active(&self) -> Result<Guid, String>;
    fn exists(&self, id: Guid) -> Result<bool, String>;
    fn duplicate(&mut self, source: Guid, target: Guid) -> Result<(), String>;
    fn read_limits(&self, id: Guid) -> Result<Limits, String>;
    fn write_limits(&mut self, id: Guid, limits: Limits) -> Result<(), String>;
    fn activate(&mut self, id: Guid) -> Result<(), String>;
    fn delete(&mut self, id: Guid) -> Result<(), String>;
}

#[derive(Clone, Copy)]
struct Recovery {
    original: Guid,
    temporary: Guid,
    target_mhz: u32,
}

fn recovery_path() -> Result<PathBuf, String> {
    crate::windows::recovery::recovery_path("cpu-recovery.txt")
}

fn read_recovery(path: &Path) -> Result<Option<Recovery>, String> {
    let Some(contents) = read_optional(path)? else {
        return Ok(None);
    };
    let lines: Vec<_> = contents.lines().collect();
    let ["1", original, temporary, target] = lines.as_slice() else {
        return Err("CPU recovery record has an invalid format".into());
    };
    let recovery = Recovery {
        original: original.parse()?,
        temporary: temporary.parse()?,
        target_mhz: target.parse().map_err(|_| "Invalid recovery target")?,
    };
    if recovery.original == recovery.temporary || !CPU_MHZ.contains(&recovery.target_mhz) {
        return Err("CPU recovery record has invalid values".into());
    }
    Ok(Some(recovery))
}

pub fn status() -> Result<CpuStatus, String> {
    let power = WindowsPower;
    let active = power.active()?;
    let limits = power.read_limits(active)?;
    let recovery = match read_recovery(&recovery_path()?)? {
        Some(record) => Some(recovery_status(&power, active, record)?),
        None => None,
    };
    Ok(CpuStatus {
        active_scheme: active.to_string(),
        limits: frequency_classes(limits),
        recovery,
    })
}

fn recovery_status(
    power: &impl PowerBackend,
    active: Guid,
    record: Recovery,
) -> Result<CpuRecoveryStatus, String> {
    let original_scheme_exists = power.exists(record.original)?;
    Ok(CpuRecoveryStatus {
        original_scheme: record.original.to_string(),
        clockcap_scheme: record.temporary.to_string(),
        requested_mhz: record.target_mhz,
        clockcap_scheme_active: active == record.temporary,
        original_scheme_exists,
        state: classify_recovery(active, record, original_scheme_exists),
    })
}

fn classify_recovery(active: Guid, record: Recovery, original_exists: bool) -> CpuRecoveryState {
    if active == record.temporary {
        if original_exists {
            CpuRecoveryState::ReadyToRestore
        } else {
            CpuRecoveryState::OriginalMissing
        }
    } else {
        CpuRecoveryState::OriginalAlreadyInactive
    }
}

pub fn apply(mhz: u32) -> Result<CpuApplied, String> {
    if !CPU_MHZ.contains(&mhz) {
        return Err("CPU frequency must be between 100 and 64000 MHz".into());
    }
    let journal = Journal::lock(recovery_path()?, "cpu.lock")?;
    let limits = apply_policy(&mut WindowsPower, &journal, mhz)?;
    Ok(CpuApplied {
        requested_mhz: mhz,
        percentage: None,
        verified_limits: frequency_classes(limits),
    })
}

/// Applies a percentage of an explicit reference frequency as an integer MHz cap.
pub fn apply_percent(percent: u32, base_mhz: u32) -> Result<CpuApplied, String> {
    let target_mhz = percentage_limit_mhz(percent, base_mhz)?;
    let mut result = apply(target_mhz)?;
    result.percentage = Some(PercentageRequest { percent, base_mhz });
    Ok(result)
}

fn percentage_limit_mhz(percent: u32, base_mhz: u32) -> Result<u32, String> {
    if !(1..=100).contains(&percent) {
        return Err("CPU percentage must be between 1 and 100".into());
    }
    if !CPU_MHZ.contains(&base_mhz) {
        return Err("Reference frequency must be between 100 and 64000 MHz".into());
    }
    let target_mhz = base_mhz * percent / 100;
    if !CPU_MHZ.contains(&target_mhz) {
        return Err(
            "Calculated CPU limit is below 100 MHz; choose a higher percentage or reference".into(),
        );
    }
    Ok(target_mhz)
}

pub fn restore() -> Result<CpuRestore, String> {
    restore_matching(None)
}

/// Restores only the power scheme shown to the caller before confirmation.
pub fn restore_if_scheme(scheme: &str) -> Result<CpuRestore, String> {
    restore_matching(Some(scheme.parse()?))
}

fn restore_matching(expected_scheme: Option<Guid>) -> Result<CpuRestore, String> {
    let journal = Journal::lock(recovery_path()?, "cpu.lock")?;
    restore_with_expected(&mut WindowsPower, &journal, expected_scheme)
}

fn restore_with_expected(
    power: &mut impl PowerBackend,
    journal: &Journal,
    expected_scheme: Option<Guid>,
) -> Result<CpuRestore, String> {
    let recovery = read_recovery(&journal.path)?;
    if expected_scheme
        .is_some_and(|scheme| recovery.is_none_or(|record| record.temporary != scheme))
    {
        return Err("CPU recovery record changed; refresh and confirm again".into());
    }
    let Some(recovery) = recovery else {
        return Ok(CpuRestore::NoRecord);
    };
    let switched = restore_policy(power, journal, recovery)?;
    Ok(if switched {
        CpuRestore::OriginalSchemeRestored
    } else {
        CpuRestore::CurrentSchemeKept
    })
}

fn apply_policy(
    power: &mut impl PowerBackend,
    journal: &Journal,
    mhz: u32,
) -> Result<Limits, String> {
    if read_recovery(&journal.path)?.is_some() {
        return Err("Run clockcap cpu restore before applying another limit".into());
    }
    let original = power.active()?;
    let current = power.read_limits(original)?;
    let requested = current.map(|domain| domain.map(|_| [mhz; 2]));
    let temporary = power.new_id()?;
    if power.exists(temporary)? {
        return Err("The generated power scheme already exists".into());
    }
    let recovery = Recovery {
        original,
        temporary,
        target_mhz: mhz,
    };
    journal.create(&format!(
        "1\n{}\n{}\n{}\n",
        recovery.original, recovery.temporary, recovery.target_mhz
    ))?;

    let result = (|| {
        power.duplicate(original, temporary)?;
        power.write_limits(temporary, requested)?;
        if power.read_limits(temporary)? != requested {
            return Err("CPU frequency policy did not match the requested values".into());
        }
        if power.active()? != original {
            return Err("The active power scheme changed during apply".into());
        }
        power.activate(temporary)?;
        if power.active()? != temporary || power.read_limits(temporary)? != requested {
            return Err("Could not verify the active CPU frequency policy".into());
        }
        Ok(requested)
    })();
    match result {
        Ok(limits) => Ok(limits),
        Err(error) => match restore_policy(power, journal, recovery) {
            Ok(_) => Err(error),
            Err(rollback) => Err(format!("{error}; recovery is still pending: {rollback}")),
        },
    }
}

fn restore_policy(
    power: &mut impl PowerBackend,
    journal: &Journal,
    recovery: Recovery,
) -> Result<bool, String> {
    let switched = power.active()? == recovery.temporary;
    if switched {
        if !power.exists(recovery.original)? {
            return Err("The original power scheme is missing; select another power scheme before cleaning up".into());
        }
        if power.active()? != recovery.temporary {
            return Err("The active scheme changed during restore; retry cleanup".into());
        }
        power.activate(recovery.original)?;
        if power.active()? != recovery.original {
            return Err("Could not verify restoration of the original power scheme".into());
        }
    }
    if power.exists(recovery.temporary)? {
        if power.active()? == recovery.temporary {
            return Err("The ClockCap power scheme is still active; retry restore".into());
        }
        power.delete(recovery.temporary)?;
    }
    journal.clear()?;
    Ok(switched)
}

fn frequency_classes(limits: Limits) -> [Option<FrequencyClassLimit>; 2] {
    limits.map(|entry| entry.map(|[ac_mhz, dc_mhz]| FrequencyClassLimit { ac_mhz, dc_mhz }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct FakePower {
        active: Guid,
        original: Guid,
        temporary: Guid,
        copied: Option<Limits>,
        fail_write: bool,
        fail_delete: bool,
    }

    impl FakePower {
        fn new() -> Self {
            Self {
                active: "10000000-0000-0000-0000-000000000000".parse().unwrap(),
                original: "10000000-0000-0000-0000-000000000000".parse().unwrap(),
                temporary: "20000000-0000-0000-0000-000000000000".parse().unwrap(),
                copied: None,
                fail_write: false,
                fail_delete: false,
            }
        }
    }

    impl PowerBackend for FakePower {
        fn new_id(&self) -> Result<Guid, String> {
            Ok(self.temporary)
        }
        fn active(&self) -> Result<Guid, String> {
            Ok(self.active)
        }
        fn exists(&self, id: Guid) -> Result<bool, String> {
            Ok(id == self.original || (id == self.temporary && self.copied.is_some()))
        }
        fn duplicate(&mut self, source: Guid, target: Guid) -> Result<(), String> {
            assert_eq!((source, target), (self.original, self.temporary));
            self.copied = Some(self.read_limits(source)?);
            Ok(())
        }
        fn read_limits(&self, id: Guid) -> Result<Limits, String> {
            if id == self.original {
                Ok([Some([0, 0]), None])
            } else {
                assert_eq!(id, self.temporary);
                self.copied.ok_or_else(|| "missing scheme".into())
            }
        }
        fn write_limits(&mut self, id: Guid, limits: Limits) -> Result<(), String> {
            assert_eq!(id, self.temporary);
            self.copied = Some(limits);
            if self.fail_write {
                Err("injected partial write".into())
            } else {
                Ok(())
            }
        }
        fn activate(&mut self, id: Guid) -> Result<(), String> {
            self.active = id;
            Ok(())
        }
        fn delete(&mut self, id: Guid) -> Result<(), String> {
            assert_eq!(id, self.temporary);
            assert_ne!(id, self.active);
            if self.fail_delete {
                return Err("injected cleanup failure".into());
            }
            self.copied = None;
            Ok(())
        }
    }

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!("clockcap-{}", WindowsPower.new_id().unwrap())))
        }
        fn journal(&self) -> Journal {
            Journal::lock(self.0.join("recovery.txt"), "cpu.lock").unwrap()
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn applies_to_a_copy_and_restores_after_reopening_the_record() {
        let directory = TestDirectory::new();
        let mut power = FakePower::new();
        {
            let journal = directory.journal();
            let target_mhz = percentage_limit_mhz(70, 3700).unwrap();
            assert_eq!(
                apply_policy(&mut power, &journal, target_mhz).unwrap(),
                [Some([2590, 2590]), None]
            );
            assert_eq!(power.active, power.temporary);
            assert!(apply_policy(&mut power, &journal, 1800).is_err());
        }
        let journal = directory.journal();
        let recovery = read_recovery(&journal.path).unwrap().unwrap();
        assert!(restore_policy(&mut power, &journal, recovery).unwrap());
        assert_eq!(power.active, power.original);
        assert!(power.copied.is_none());
        assert!(read_recovery(&journal.path).unwrap().is_none());
    }

    #[test]
    fn computes_a_cap_without_exceeding_the_requested_fraction() {
        assert_eq!(percentage_limit_mhz(70, 3696).unwrap(), 2587);
        assert_eq!(percentage_limit_mhz(100, 64000).unwrap(), 64000);
        assert_eq!(percentage_limit_mhz(1, 10000).unwrap(), 100);
    }

    #[test]
    fn rejects_percentages_and_frequencies_outside_the_supported_range() {
        for (percent, base) in [(0, 3700), (101, 3700), (50, 99), (100, u32::MAX), (1, 3700)] {
            assert!(percentage_limit_mhz(percent, base).is_err());
        }
    }

    #[test]
    fn failed_write_preserves_recovery_until_cleanup_succeeds() {
        let directory = TestDirectory::new();
        let journal = directory.journal();
        let mut power = FakePower::new();
        power.fail_write = true;
        power.fail_delete = true;
        let error = apply_policy(&mut power, &journal, 2500).unwrap_err();
        assert!(error.contains("recovery is still pending"));
        assert_eq!(power.active, power.original);
        let recovery = read_recovery(&journal.path).unwrap().unwrap();
        power.fail_delete = false;
        assert!(!restore_policy(&mut power, &journal, recovery).unwrap());
        assert!(power.copied.is_none());
    }

    #[test]
    fn restore_keeps_a_power_scheme_selected_after_apply() {
        let directory = TestDirectory::new();
        let journal = directory.journal();
        let mut power = FakePower::new();
        apply_policy(&mut power, &journal, 2500).unwrap();
        let selected = "30000000-0000-0000-0000-000000000000".parse().unwrap();
        power.active = selected;
        let recovery = read_recovery(&journal.path).unwrap().unwrap();
        assert!(!restore_policy(&mut power, &journal, recovery).unwrap());
        assert_eq!(power.active, selected);
        assert!(power.copied.is_none());
    }

    #[test]
    fn conditional_restore_preserves_a_replaced_cpu_scheme_and_record() {
        let directory = TestDirectory::new();
        let journal = directory.journal();
        let mut power = FakePower::new();
        apply_policy(&mut power, &journal, 2500).unwrap();
        let previous = "30000000-0000-0000-0000-000000000000".parse().unwrap();
        assert!(restore_with_expected(&mut power, &journal, Some(previous)).is_err());
        assert_eq!(power.active, power.temporary);
        assert!(power.copied.is_some());
        assert_eq!(
            read_recovery(&journal.path).unwrap().unwrap().temporary,
            power.temporary
        );
        let expected = power.temporary;
        assert_eq!(
            restore_with_expected(&mut power, &journal, Some(expected)).unwrap(),
            CpuRestore::OriginalSchemeRestored
        );
    }

    #[test]
    fn classifies_cpu_recovery_from_active_scheme_and_original_presence() {
        let mut power = FakePower::new();
        let directory = TestDirectory::new();
        let journal = directory.journal();
        apply_policy(&mut power, &journal, 2500).unwrap();
        let record = read_recovery(&journal.path).unwrap().unwrap();
        assert_eq!(
            classify_recovery(power.active, record, true),
            CpuRecoveryState::ReadyToRestore
        );
        assert_eq!(
            classify_recovery(power.active, record, false),
            CpuRecoveryState::OriginalMissing
        );
        let other = "30000000-0000-0000-0000-000000000000".parse().unwrap();
        assert_eq!(
            classify_recovery(other, record, true),
            CpuRecoveryState::OriginalAlreadyInactive
        );
    }
}

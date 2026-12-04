//! CPU policy operations using a recoverable, dedicated Windows power scheme.

use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::ops::RangeInclusive;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use crate::windows::power::{Guid, WindowsPower};

const CPU_MHZ: RangeInclusive<u32> = 100..=64000;

pub(crate) type Limits = [Option<[u32; 2]>; 2];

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

struct Journal {
    path: PathBuf,
    _lock: File,
}

impl Journal {
    fn lock(path: PathBuf) -> Result<Self, String> {
        let directory = path.parent().ok_or("Recovery path has no parent")?;
        fs::create_dir_all(directory)
            .map_err(|e| format!("Could not create data directory: {e}"))?;
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(directory.join("cpu.lock"))
            .map_err(|e| format!("Could not lock the CPU recovery record: {e}"))?;
        Ok(Self { path, _lock: lock })
    }

    fn create(&self, recovery: Recovery) -> Result<(), String> {
        let publishing = self.path.with_extension("pending");
        let mut file = File::create(&publishing)
            .map_err(|e| format!("Could not prepare CPU recovery record: {e}"))?;
        writeln!(
            file,
            "1\n{}\n{}\n{}",
            recovery.original, recovery.temporary, recovery.target_mhz
        )
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("Could not persist CPU recovery record: {e}"))?;
        drop(file);
        fs::rename(&publishing, &self.path)
            .map_err(|e| format!("Could not publish CPU recovery record: {e}"))
    }

    fn clear(&self) -> Result<(), String> {
        fs::remove_file(&self.path).map_err(|e| format!("Could not clear CPU recovery record: {e}"))
    }
}

fn recovery_path() -> Result<PathBuf, String> {
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or("LOCALAPPDATA is unavailable")?;
    Ok(local.join("ClockCap").join("cpu-recovery.txt"))
}

fn read_recovery(path: &Path) -> Result<Option<Recovery>, String> {
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("Could not read CPU recovery record: {error}")),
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

pub fn status() -> Result<String, String> {
    let power = WindowsPower;
    let active = power.active()?;
    let limits = power.read_limits(active)?;
    let mut result = format!("Active power scheme: {active}\n{}", format_limits(limits));
    if let Some(recovery) = read_recovery(&recovery_path()?)? {
        let relationship = if active == recovery.temporary {
            "active"
        } else {
            "inactive"
        };
        result.push_str(&format!(
            "\nClockCap recovery record: {relationship}, requested {} MHz",
            recovery.target_mhz
        ));
    }
    Ok(result)
}

pub fn apply(mhz: u32) -> Result<String, String> {
    if !CPU_MHZ.contains(&mhz) {
        return Err("CPU frequency must be between 100 and 64000 MHz".into());
    }
    let journal = Journal::lock(recovery_path()?)?;
    let limits = apply_policy(&mut WindowsPower, &journal, mhz)?;
    Ok(format!(
        "CPU frequency policy applied and read back. Runtime frequency has not been verified.\n{}",
        format_limits(limits)
    ))
}

/// Applies a percentage of an explicit reference frequency as an integer MHz cap.
pub fn apply_percent(percent: u32, base_mhz: u32) -> Result<String, String> {
    let target_mhz = percentage_limit_mhz(percent, base_mhz)?;
    let result = apply(target_mhz)?;
    Ok(format!(
        "{percent}% of {base_mhz} MHz -> {target_mhz} MHz\n{result}"
    ))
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

pub fn restore() -> Result<String, String> {
    let journal = Journal::lock(recovery_path()?)?;
    let Some(recovery) = read_recovery(&journal.path)? else {
        return Ok("No ClockCap CPU recovery record".into());
    };
    let switched = restore_policy(&mut WindowsPower, &journal, recovery)?;
    Ok(if switched {
        "Restored the original power scheme"
    } else {
        "Kept the current power scheme and finished ClockCap cleanup"
    }
    .into())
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
    journal.create(recovery)?;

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

fn format_limits(limits: Limits) -> String {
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
            Some([ac, dc]) => format!(
                "CPU frequency class {index}: AC {}, DC {}",
                display(ac),
                display(dc)
            ),
            None => format!("CPU frequency class {index}: setting unavailable"),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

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
            Journal::lock(self.0.join("recovery.txt")).unwrap()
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
}

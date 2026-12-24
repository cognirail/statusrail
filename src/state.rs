//! JSON state files that several status line processes may touch at once.
//!
//! Claude Code starts a new render while the previous one may still be running, and several sessions share the daily
//! spend file. [`update`] therefore holds an exclusive lock for the whole read-modify-write and replaces the file with
//! a rename, so a reader never sees a half-written file and a killed process leaves the old content intact.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::Serialize;
use serde::de::DeserializeOwned;

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

/// The file's content, or `T::default()` when it is missing or unreadable.
pub fn read<T: Default + DeserializeOwned>(path: &Path) -> T {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn replace_with(path: &Path, bytes: &[u8], durable: bool) -> io::Result<()> {
    let temp = sibling(path, &format!(".{}.tmp", std::process::id()));
    let written = File::create(&temp).and_then(|mut file| {
        // The new file takes the mode of the one it replaces: a file the user made private stays private.
        if let Ok(existing) = fs::metadata(path) {
            file.set_permissions(existing.permissions())?;
        }
        file.write_all(bytes)?;
        if durable { file.sync_all() } else { Ok(()) }
    });
    written
        .and_then(|()| fs::rename(&temp, path))
        .inspect_err(|_| {
            let _ = fs::remove_file(&temp);
        })
}

/// Replaces the file's content atomically: readers see the old bytes or the new bytes, never a mix.
pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace_with(path, bytes, false)
}

/// [`replace`] for files the user owns (their config, Claude Code's settings): also flushed to disk before the
/// rename, so a crash cannot leave them empty. State files skip this; they are rebuilt and written every few seconds.
pub fn replace_durable(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace_with(path, bytes, true)
}

/// Replaces the file's content with `value` as JSON, atomically.
pub fn write<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    replace(path, &serde_json::to_vec(value)?)
}

/// Locks, reads, lets `change` modify the value, then writes it back. Returns what `change` returns.
///
/// The lock is a separate `<name>.lock` file so the rename does not swap the locked inode. The OS releases it when
/// the process exits, including when Claude Code kills an in-flight render.
pub fn update<T, R>(path: &Path, change: impl FnOnce(&mut T) -> R) -> io::Result<R>
where
    T: Default + DeserializeOwned + Serialize,
{
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let lock = File::create(sibling(path, ".lock"))?;
    lock.lock()?;
    let mut value: T = read(path);
    let result = change(&mut value);
    write(path, &value)?;
    Ok(result)
}

const DAY: Duration = Duration::from_hours(24);

/// Per-session files: transcript scan progress and cached custom command output.
fn is_session_state(name: &str) -> bool {
    name.starts_with("scan-") || name.starts_with("custom-")
}

fn is_older_than(path: &Path, age: Duration, now: SystemTime) -> bool {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .is_ok_and(|modified| {
            now.duration_since(modified)
                .is_ok_and(|elapsed| elapsed > age)
        })
}

/// Deletes per-session state files that no render has touched for `max_age`, so the cache directory does not grow
/// by a few files per session forever. Does the work at most once a day; a stamp file remembers the last run.
/// Returns how many files were deleted. A session resumed after its state is gone is simply scanned again.
pub fn prune(dir: &Path, max_age: Duration, now: SystemTime) -> io::Result<usize> {
    let stamp = dir.join("prune.stamp");
    if stamp.exists() && !is_older_than(&stamp, DAY, now) {
        return Ok(0);
    }
    fs::create_dir_all(dir)?;
    File::create(&stamp)?.set_modified(now)?;
    let stale = fs::read_dir(dir)?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_str().is_some_and(is_session_state))
        .map(|entry| entry.path())
        .filter(|path| is_older_than(path, max_age, now));
    Ok(stale.filter(|path| fs::remove_file(path).is_ok()).count())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("statusrail-state-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    #[test]
    fn replacing_a_private_file_keeps_it_private() {
        use std::os::unix::fs::PermissionsExt;

        let file = temp_dir("mode").join("config.toml");
        fs::write(&file, "old").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        replace_durable(&file, b"new").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "new");
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        replace(&file, b"newer").unwrap();
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn update_creates_then_modifies() {
        let dir = temp_dir("update");
        let file = dir.join("nested").join("counts.json");
        let first = update(&file, |counts: &mut BTreeMap<String, u64>| {
            *counts.entry("a".to_owned()).or_default() += 1;
            counts.len()
        })
        .unwrap();
        assert_eq!(first, 1);
        update(&file, |counts: &mut BTreeMap<String, u64>| {
            *counts.entry("a".to_owned()).or_default() += 1;
        })
        .unwrap();
        let counts: BTreeMap<String, u64> = read(&file);
        assert_eq!(counts.get("a"), Some(&2));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn corrupt_file_reads_as_default() {
        let dir = temp_dir("corrupt");
        let file = dir.join("broken.json");
        fs::write(&file, "{not json").unwrap();
        let counts: BTreeMap<String, u64> = read(&file);
        assert!(counts.is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn prune_removes_only_stale_session_files_and_runs_once_a_day() {
        let dir = temp_dir("prune");
        let now = SystemTime::now();
        let touch = |name: &str, age_days: u32| {
            let file = File::create(dir.join(name)).unwrap();
            file.set_modified(now - DAY * age_days).unwrap();
        };
        touch("scan-old.json", 9);
        touch("scan-old.json.lock", 9);
        touch("custom-quota-old.json", 9);
        touch("scan-fresh.json", 1);
        touch("daily.json", 30);

        assert_eq!(prune(&dir, DAY * 7, now).unwrap(), 3);
        assert!(!dir.join("scan-old.json").exists());
        assert!(dir.join("scan-fresh.json").exists());
        assert!(
            dir.join("daily.json").exists(),
            "shared state is never pruned"
        );

        touch("scan-later.json", 9);
        assert_eq!(
            prune(&dir, DAY * 7, now).unwrap(),
            0,
            "second run the same day is skipped"
        );
        assert_eq!(
            prune(&dir, DAY * 7, now + DAY * 2).unwrap(),
            1,
            "scan-later goes, scan-fresh is 3 days old"
        );
        assert!(dir.join("scan-fresh.json").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn concurrent_updates_do_not_lose_writes() {
        let dir = temp_dir("race");
        let file = dir.join("n.json");
        let bump_25_times = || (0..25).for_each(|_| update(&file, |n: &mut u64| *n += 1).unwrap());
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(bump_25_times);
            }
        });
        let total: u64 = read(&file);
        assert_eq!(total, 200);
        fs::remove_dir_all(&dir).unwrap();
    }
}

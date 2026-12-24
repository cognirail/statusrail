//! JSON state files that several status line processes may touch at once.
//!
//! Claude Code starts a new render while the previous one may still be running, and several sessions share the daily
//! spend file. [`update`] therefore holds an exclusive lock for the whole read-modify-write and replaces the file with
//! a rename, so a reader never sees a half-written file and a killed process leaves the old content intact.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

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

/// Replaces the file's content atomically: readers see the old bytes or the new bytes, never a mix.
pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temp = sibling(path, &format!(".{}.tmp", std::process::id()));
    fs::write(&temp, bytes)?;
    fs::rename(&temp, path)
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

//! Test support: a throwaway home directory and an [`Env`] that points into it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use chrono::Local;

use crate::env::Env;
use crate::input::Input;

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A temp directory with `home/` and `cache/` inside, removed on drop. `env.home` and `env.cache_dir` point at them;
/// `env.now` is the current time and may be overwritten by the test.
#[derive(Debug)]
pub struct Sandbox {
    pub dir: PathBuf,
    pub env: Env,
}

impl Sandbox {
    /// `vars` are extra environment variables the code under test should see.
    pub fn new(name: &str, vars: &[(&str, &str)]) -> Self {
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("statusrail-{name}-{}-{unique}", std::process::id()));
        let home = dir.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let mut all: HashMap<String, String> = vars
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect();
        all.insert("HOME".to_owned(), home.display().to_string());
        all.insert(
            "STATUSRAIL_CACHE_DIR".to_owned(),
            dir.join("cache").display().to_string(),
        );
        Self {
            dir,
            env: Env::from_vars(all, Local::now()),
        }
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Parses a stdin payload, panicking on malformed JSON.
pub fn input(json: &str) -> Input {
    Input::parse(json).unwrap()
}

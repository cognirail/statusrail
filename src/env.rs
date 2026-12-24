//! Everything statusrail reads from the machine besides stdin: directories, the clock and environment variables.
//! Widgets take these from [`Env`] instead of the process, so tests can point them at a temp directory.

use std::collections::HashMap;
use std::path::PathBuf;

use chrono::{DateTime, Local};

#[derive(Debug, Clone)]
pub struct Env {
    pub home: PathBuf,
    /// Where statusrail keeps its own state (spend baselines, scan offsets, command output caches).
    pub cache_dir: PathBuf,
    pub config_path: PathBuf,
    pub now: DateTime<Local>,
    /// False when `NO_COLOR` is set; the renderer then strips ANSI sequences from the output.
    pub color: bool,
    vars: HashMap<String, String>,
}

impl Env {
    pub fn from_process() -> Self {
        let vars = std::env::vars_os()
            .filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?)))
            .collect();
        Self::from_vars(vars, Local::now())
    }

    pub fn from_vars(vars: HashMap<String, String>, now: DateTime<Local>) -> Self {
        let lookup = |key: &str| {
            vars.get(key)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        let home = lookup("HOME").unwrap_or_default();
        let cache_dir = lookup("STATUSRAIL_CACHE_DIR").unwrap_or_else(|| {
            lookup("XDG_CACHE_HOME")
                .unwrap_or_else(|| home.join(".cache"))
                .join("statusrail")
        });
        let config_path = lookup("STATUSRAIL_CONFIG").unwrap_or_else(|| {
            lookup("XDG_CONFIG_HOME")
                .unwrap_or_else(|| home.join(".config"))
                .join("statusrail")
                .join("config.toml")
        });
        let color = !vars.contains_key("NO_COLOR");
        Self {
            home,
            cache_dir,
            config_path,
            now,
            color,
            vars,
        }
    }

    /// A non-empty environment variable.
    pub fn var(&self, key: &str) -> Option<&str> {
        self.vars
            .get(key)
            .map(String::as_str)
            .filter(|value| !value.is_empty())
    }

    /// Expands a leading `~/` to the home directory.
    pub fn expand(&self, path: &str) -> PathBuf {
        match path.strip_prefix("~/") {
            Some(rest) => self.home.join(rest),
            None if path == "~" => self.home.clone(),
            None => PathBuf::from(path),
        }
    }

    /// A state file under the cache directory. `key` comes from stdin (a session id), so anything that is not
    /// `[A-Za-z0-9_-]` is replaced before it becomes part of a path.
    pub fn state_file(&self, prefix: &str, key: &str) -> PathBuf {
        let safe: String = key
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.cache_dir.join(format!("{prefix}-{safe}.json"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> Env {
        let vars = pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect();
        Env::from_vars(vars, Local::now())
    }

    #[test]
    fn defaults_follow_home() {
        let env = env(&[("HOME", "/h")]);
        assert_eq!(env.cache_dir, PathBuf::from("/h/.cache/statusrail"));
        assert_eq!(
            env.config_path,
            PathBuf::from("/h/.config/statusrail/config.toml")
        );
        assert!(env.color);
    }

    #[test]
    fn overrides_and_no_color() {
        let env = env(&[
            ("HOME", "/h"),
            ("STATUSRAIL_CACHE_DIR", "/c"),
            ("NO_COLOR", "1"),
        ]);
        assert_eq!(env.cache_dir, PathBuf::from("/c"));
        assert!(!env.color);
    }

    #[test]
    fn state_file_cannot_escape_the_cache_dir() {
        let env = env(&[("HOME", "/h")]);
        assert_eq!(
            env.state_file("scan", "../../etc/x"),
            PathBuf::from("/h/.cache/statusrail/scan-______etc_x.json")
        );
    }

    #[test]
    fn expand_tilde() {
        let env = env(&[("HOME", "/h")]);
        assert_eq!(env.expand("~/a/b"), PathBuf::from("/h/a/b"));
        assert_eq!(env.expand("/abs"), PathBuf::from("/abs"));
    }
}

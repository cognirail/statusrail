//! `statusrail setup`: points Claude Code's `statusLine` setting at this binary.
//!
//! Only the `statusLine` object is touched: `type`, `command` and `refreshInterval` are set, every other key in the
//! file (and any other key inside `statusLine`, such as `padding`) is kept in place and in order.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Map, Value, json};

use crate::cli;
use crate::config::Config;
use crate::env::Env;
use crate::state;

/// The `statusLine` value after setup: the existing object with the three managed keys replaced.
fn status_line(existing: Option<&Value>, command: &str, refresh_interval: u32) -> Value {
    let mut object = existing
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    object.insert("type".to_owned(), json!("command"));
    object.insert("command".to_owned(), json!(command));
    object.insert("refreshInterval".to_owned(), json!(refresh_interval));
    Value::Object(object)
}

/// The settings file content after setup. `current` is the file's text, or `None` when it does not exist.
/// A file that is not a JSON object is an error: setup never overwrites something it cannot read.
fn updated_settings(
    current: Option<&str>,
    command: &str,
    refresh_interval: u32,
) -> Result<String, String> {
    let mut root: Map<String, Value> = match current {
        None => Map::new(),
        Some(text) if text.trim().is_empty() => Map::new(),
        Some(text) => {
            serde_json::from_str(text).map_err(|error| format!("not a JSON object ({error})"))?
        }
    };
    let line = status_line(root.get("statusLine"), command, refresh_interval);
    root.insert("statusLine".to_owned(), line);
    let text = serde_json::to_string_pretty(&root).map_err(|error| error.to_string())?;
    Ok(format!("{text}\n"))
}

/// The command Claude Code should run. Claude Code passes it to a shell, so a path with characters the shell would
/// interpret is single-quoted.
fn shell_command(executable: &Path) -> String {
    let path = executable.display().to_string();
    let plain = path
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-+".contains(c));
    if plain {
        path
    } else {
        format!("'{}'", path.replace('\'', r"'\''"))
    }
}

const USAGE: &str = "\
Usage: statusrail setup [--print] [--settings <path>]

  --print            Print the statusLine snippet instead of writing it
  --settings <path>  The settings file to update (default: Claude Code's user settings.json)";

#[derive(Debug, Default, PartialEq)]
struct Options {
    print: bool,
    settings: Option<PathBuf>,
}

/// Anything not understood is an error: setup writes a settings file, so it must never guess what was meant.
fn options(args: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--print" => options.print = true,
            "--settings" => {
                let path = rest.next().ok_or("--settings needs a path")?;
                options.settings = Some(PathBuf::from(path));
            }
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    Ok(options)
}

fn settings_path(env: &Env, explicit: Option<PathBuf>) -> PathBuf {
    explicit.unwrap_or_else(|| {
        env.var("CLAUDE_CONFIG_DIR")
            .map_or_else(|| env.home.join(".claude"), PathBuf::from)
            .join("settings.json")
    })
}

fn write_settings(path: &Path, command: &str, refresh_interval: u32) -> Result<(), String> {
    // A symlinked settings file (dotfile managers) keeps its link: the target is replaced, not the link.
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let current = match std::fs::read_to_string(&target) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("cannot read {}: {error}", target.display())),
    };
    let updated = updated_settings(current.as_deref(), command, refresh_interval)
        .map_err(|error| format!("{} is {error}; left unchanged", target.display()))?;
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
    }
    state::replace_durable(&target, updated.as_bytes())
        .map_err(|error| format!("cannot write {}: {error}", target.display()))
}

pub fn run(env: &Env, args: &[String]) -> ExitCode {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        cli::out(USAGE);
        return ExitCode::SUCCESS;
    }
    let options = match options(args) {
        Ok(options) => options,
        Err(error) => {
            cli::err(&format!("statusrail setup: {error}\n\n{USAGE}"));
            return ExitCode::from(2);
        }
    };
    let executable = match std::env::current_exe() {
        Ok(path) => path,
        Err(error) => {
            cli::err(&format!(
                "statusrail setup: cannot find my own path: {error}"
            ));
            return ExitCode::FAILURE;
        }
    };
    let command = shell_command(&executable);
    let refresh_interval = Config::load(&env.config_path)
        .config
        .general
        .refresh_interval
        .get();
    if options.print {
        let snippet = json!({ "statusLine": status_line(None, &command, refresh_interval) });
        cli::out(&serde_json::to_string_pretty(&snippet).unwrap_or_default());
        return ExitCode::SUCCESS;
    }
    let path = settings_path(env, options.settings);
    match write_settings(&path, &command, refresh_interval) {
        Ok(()) => {
            cli::out(&format!(
                "statusLine → {command} (refreshInterval {refresh_interval}s) in {}\nRestart Claude Code or run /statusline to see it.",
                path.display()
            ));
            ExitCode::SUCCESS
        }
        Err(error) => {
            cli::err(&format!("statusrail setup: {error}"));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Sandbox;

    #[test]
    fn missing_file_gets_only_status_line() {
        let text = updated_settings(None, "/bin/statusrail", 5).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            value,
            json!({"statusLine": {"type": "command", "command": "/bin/statusrail", "refreshInterval": 5}})
        );
        assert!(text.ends_with("}\n"));
    }

    #[test]
    fn other_keys_keep_their_place_and_extra_status_line_keys_survive() {
        let current = r#"{"model":"opus","statusLine":{"type":"command","command":"bash old.sh","padding":2},"hooks":{}}"#;
        let text = updated_settings(Some(current), "/bin/statusrail", 3).unwrap();
        let root: Map<String, Value> = serde_json::from_str(&text).unwrap();
        assert_eq!(
            root.keys().collect::<Vec<_>>(),
            ["model", "statusLine", "hooks"]
        );
        assert_eq!(
            root["statusLine"],
            json!({"type": "command", "command": "/bin/statusrail", "padding": 2, "refreshInterval": 3})
        );
    }

    #[test]
    fn running_twice_changes_nothing() {
        let once = updated_settings(None, "/bin/statusrail", 5).unwrap();
        let twice = updated_settings(Some(&once), "/bin/statusrail", 5).unwrap();
        assert_eq!(once, twice);
    }

    #[test]
    fn unreadable_json_is_left_alone() {
        let sandbox = Sandbox::new("setup-broken", &[]);
        let path = sandbox.dir.join("settings.json");
        std::fs::write(&path, "{ broken").unwrap();
        let error = write_settings(&path, "/bin/statusrail", 5).unwrap_err();
        assert!(error.contains("left unchanged"), "{error}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ broken");
        assert!(updated_settings(Some("[1,2]"), "/bin/statusrail", 5).is_err());
    }

    #[test]
    fn symlinked_settings_stay_a_symlink() {
        let sandbox = Sandbox::new("setup-symlink", &[]);
        let real = sandbox.dir.join("real.json");
        let link = sandbox.dir.join("settings.json");
        std::fs::write(&real, r#"{"model":"opus"}"#).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        write_settings(&link, "/bin/statusrail", 5).unwrap();
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        let root: Value = serde_json::from_str(&std::fs::read_to_string(&real).unwrap()).unwrap();
        assert_eq!(root["model"], "opus");
        assert_eq!(root["statusLine"]["command"], "/bin/statusrail");
    }

    #[test]
    fn settings_path_prefers_flag_then_claude_config_dir() {
        let sandbox = Sandbox::new("setup-path", &[("CLAUDE_CONFIG_DIR", "/cfg")]);
        assert_eq!(
            settings_path(&sandbox.env, Some(PathBuf::from("/x/s.json"))),
            PathBuf::from("/x/s.json")
        );
        assert_eq!(
            settings_path(&sandbox.env, None),
            PathBuf::from("/cfg/settings.json")
        );
        let plain = Sandbox::new("setup-path-home", &[]);
        assert_eq!(
            settings_path(&plain.env, None),
            plain.env.home.join(".claude").join("settings.json")
        );
    }

    #[test]
    fn arguments_that_are_not_understood_are_errors() {
        let args = |list: &[&str]| list.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
        assert_eq!(options(&[]), Ok(Options::default()));
        assert_eq!(
            options(&args(&["--settings", "/x/s.json", "--print"])),
            Ok(Options {
                print: true,
                settings: Some(PathBuf::from("/x/s.json")),
            })
        );
        assert!(options(&args(&["--settings"])).is_err());
        assert!(options(&args(&["--settings=/x/s.json"])).is_err());
        assert!(options(&args(&["--dry-run"])).is_err());
    }

    #[test]
    fn paths_with_shell_characters_are_quoted() {
        assert_eq!(
            shell_command(Path::new("/usr/local/bin/statusrail")),
            "/usr/local/bin/statusrail"
        );
        assert_eq!(
            shell_command(Path::new("/Users/a b/it's/statusrail")),
            r"'/Users/a b/it'\''s/statusrail'"
        );
    }
}

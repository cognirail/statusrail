//! User-defined widgets from the `[[custom]]` config tables: fixed text, or the first line a shell command prints.
//!
//! A command runs at most once per `ttl`, whether it succeeds or not, so a slow or broken command cannot stall every
//! render. Its last good output stays on screen while it fails.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::Ctx;
use crate::config::CustomWidget;
use crate::state;

/// Bytes of stdout that are kept; a status line segment is never longer.
const OUTPUT_LIMIT: u64 = 4096;

/// The cache file of one custom widget.
#[derive(Debug, Serialize, Deserialize)]
struct Cached {
    /// Hash of the command string and the directory it ran in. Editing the command or moving the session to another
    /// directory invalidates `text`: a branch name read in one project must not show in the next.
    command: u64,
    /// Epoch seconds of the last run, successful or not.
    at: i64,
    text: String,
}

/// 64-bit FNV-1a.
fn fnv1a(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The cached text, if this exact command ran less than `ttl` seconds ago.
fn fresh(cached: Option<&Cached>, command: u64, ttl: u64, now: i64) -> Option<String> {
    cached
        .filter(|cached| cached.command == command)
        .filter(|cached| u64::try_from(now - cached.at).is_ok_and(|age| age < ttl))
        .map(|cached| cached.text.clone())
}

/// Kills the command and everything it started. `sh` usually forks, and a surviving grandchild would keep running
/// and keep the pipes open.
fn stop(child: &mut Child) {
    #[cfg(unix)]
    let _ = Command::new("kill")
        .args(["-KILL", "--", &format!("-{}", child.id())])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = child.kill();
    let _ = child.wait();
}

/// The first [`OUTPUT_LIMIT`] bytes of the command's stdout, if it closed stdout and exited with success within
/// `timeout`. Otherwise the command is killed.
fn output(child: &mut Child, stdin: &str, timeout: Duration) -> Option<Vec<u8>> {
    let started = Instant::now();
    let mut input = child.stdin.take()?;
    let mut stdout = child.stdout.take()?;
    let payload = stdin.to_owned();
    // On its own thread: a command that never reads stdin must not block the render once the pipe is full. A command
    // that exits without reading closes the pipe, which is not an error.
    thread::spawn(move || {
        let _ = input.write_all(payload.as_bytes());
    });
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut kept = Vec::new();
        let _ = stdout.by_ref().take(OUTPUT_LIMIT).read_to_end(&mut kept);
        // Keep reading so a command that prints more does not stall on a full pipe.
        let _ = io::copy(&mut stdout, &mut io::sink());
        let _ = sender.send(kept);
    });
    let Ok(kept) = receiver.recv_timeout(timeout) else {
        stop(child);
        return None;
    };
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success().then_some(kept),
            Ok(None) if started.elapsed() < timeout => thread::sleep(Duration::from_millis(1)),
            _ => {
                stop(child);
                return None;
            }
        }
    }
}

/// The directory of the config file, symlinks resolved: a config linked into `~/.config` from a dotfiles repository
/// finds the scripts that sit next to the real file. `None` while there is no config file.
fn config_dir(config_path: &Path) -> Option<PathBuf> {
    let real = fs::canonicalize(config_path).ok()?;
    real.parent().map(Path::to_path_buf)
}

/// Runs `command` with `sh -c` in `dir`, with `STATUSRAIL_CONFIG_DIR` set to `config_dir`, and returns the first line
/// it prints (possibly empty), or `None` when it fails, exits non-zero or takes longer than `timeout`.
fn run(
    command: &str,
    stdin: &str,
    dir: Option<&Path>,
    config_dir: Option<&Path>,
    timeout: Duration,
) -> Option<String> {
    let mut shell = Command::new("sh");
    shell
        .arg("-c")
        .arg(command)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(dir) = dir {
        shell.current_dir(dir);
    }
    if let Some(config_dir) = config_dir {
        shell.env("STATUSRAIL_CONFIG_DIR", config_dir);
    }
    // Its own process group, so `stop` can kill the command's children without touching Claude Code's.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut shell, 0);
    let mut child = shell.spawn().ok()?;
    let bytes = output(&mut child, stdin, timeout)?;
    let text = String::from_utf8_lossy(&bytes);
    Some(text.lines().next().unwrap_or_default().to_owned())
}

/// The widget's text: `text` as is, or the first line of `command`'s stdout (cached for `ttl` seconds).
/// `None` when `when_path` does not exist or there is nothing to show.
pub fn render(ctx: &Ctx<'_>, widget: &CustomWidget) -> Option<String> {
    if let Some(path) = &widget.when_path
        && !ctx.env.expand(path).exists()
    {
        return None;
    }
    if let Some(text) = &widget.text {
        return Some(text.clone());
    }
    let command = widget.command.as_deref()?;
    let dir = ctx.input.workspace.current_dir.as_deref().map(Path::new);
    let dir = dir.filter(|dir| dir.is_dir());
    let key = fnv1a(&format!(
        "{command}\0{}",
        dir.map(|dir| dir.display().to_string()).unwrap_or_default()
    ));
    let now = ctx.env.now.timestamp();
    // One cache per session: the command reads the session's stdin (its directory, for one), so two sessions in
    // different projects must not show each other's output.
    let session = ctx.input.session_id.as_deref().unwrap_or("none");
    let file = ctx
        .env
        .state_file("custom", &format!("{}-{session}", widget.id));
    let cached: Option<Cached> = state::read(&file);
    let text = match fresh(cached.as_ref(), key, widget.ttl, now) {
        Some(text) => text,
        None => state::update(&file, |cached: &mut Option<Cached>| {
            // Another render may have run the command while this one waited for the lock.
            if let Some(text) = fresh(cached.as_ref(), key, widget.ttl, now) {
                return text;
            }
            let timeout = Duration::from_millis(widget.timeout_ms);
            let last_good = cached
                .take()
                .filter(|cached| cached.command == key)
                .map(|cached| cached.text);
            let config_dir = config_dir(&ctx.env.config_path);
            let text = run(command, &ctx.input.raw, dir, config_dir.as_deref(), timeout)
                .or(last_good)
                .unwrap_or_default();
            *cached = Some(Cached {
                command: key,
                at: now,
                text: text.clone(),
            });
            text
        })
        .ok()?,
    };
    Some(text).filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;

    use super::*;
    use crate::config::Config;
    use crate::testing::{self, Sandbox};

    const STDIN: &str = r#"{"session_id":"s1","cost":{"total_cost_usd":1.5}}"#;

    fn widget(command: &str, ttl: u64) -> CustomWidget {
        CustomWidget {
            id: "mine".to_owned(),
            text: None,
            command: Some(command.to_owned()),
            ttl,
            timeout_ms: 2000,
            when_path: None,
        }
    }

    fn show(sandbox: &Sandbox, widget: &CustomWidget) -> Option<String> {
        let input = testing::input(STDIN);
        let config = Config::default();
        render(&Ctx::new(&input, &config, &sandbox.env), widget)
    }

    /// A command that appends a line to `runs` every time it executes, then runs `then`.
    fn counted(sandbox: &Sandbox, then: &str) -> (String, PathBuf) {
        let runs = sandbox.dir.join("runs");
        (format!("echo run >> '{}'; {then}", runs.display()), runs)
    }

    fn run_count(runs: &Path) -> usize {
        fs::read_to_string(runs).map_or(0, |text| text.lines().count())
    }

    #[test]
    fn each_session_has_its_own_cache() {
        let sandbox = Sandbox::new("custom-sessions", &[]);
        // `cat` echoes stdin, so the output names the session the command ran for.
        let widget = widget("cat", 60);
        let config = Config::default();
        let show_for = |stdin: &str| {
            let input = testing::input(stdin);
            render(&Ctx::new(&input, &config, &sandbox.env), &widget)
        };
        let (a, b) = (r#"{"session_id":"a"}"#, r#"{"session_id":"b"}"#);
        assert_eq!(show_for(a).as_deref(), Some(a));
        assert_eq!(
            show_for(b).as_deref(),
            Some(b),
            "b must not read a's cached output"
        );
        assert_eq!(show_for(a).as_deref(), Some(a));
    }

    #[test]
    fn another_directory_does_not_reuse_or_fall_back_to_this_ones_output() {
        let sandbox = Sandbox::new("custom-dirs", &[]);
        let (with, without) = (sandbox.dir.join("with"), sandbox.dir.join("without"));
        fs::create_dir_all(&with).unwrap();
        fs::create_dir_all(&without).unwrap();
        fs::write(with.join("marker"), "here\n").unwrap();
        let widget = widget("cat marker", 60);
        let config = Config::default();
        let show_in = |dir: &Path| {
            let json =
                serde_json::json!({ "session_id": "s", "workspace": { "current_dir": dir } });
            let input = testing::input(&json.to_string());
            render(&Ctx::new(&input, &config, &sandbox.env), &widget)
        };
        assert_eq!(show_in(&with).as_deref(), Some("here"));
        assert_eq!(show_in(&without), None);
    }

    #[test]
    fn text_is_returned_as_written() {
        let sandbox = Sandbox::new("custom-text", &[]);
        let mut widget = widget("echo ignored", 60);
        widget.text = Some("\x1b[31mred\x1b[0m".to_owned());
        assert_eq!(
            show(&sandbox, &widget).as_deref(),
            Some("\x1b[31mred\x1b[0m")
        );
        widget.text = None;
        widget.command = None;
        assert_eq!(show(&sandbox, &widget), None);
    }

    #[test]
    fn command_shows_its_first_line_and_empty_output_hides() {
        let sandbox = Sandbox::new("custom-line", &[]);
        assert_eq!(
            show(&sandbox, &widget("printf 'one\\ntwo\\n'; echo oops >&2", 0)).as_deref(),
            Some("one")
        );
        assert_eq!(show(&sandbox, &widget("true", 0)), None);
        assert_eq!(show(&sandbox, &widget("echo; echo second", 0)), None);
    }

    #[test]
    fn command_reads_the_raw_stdin_json_in_the_workspace_dir() {
        let sandbox = Sandbox::new("custom-stdin", &[]);
        assert_eq!(show(&sandbox, &widget("cat", 0)).as_deref(), Some(STDIN));

        let dir = fs::canonicalize(&sandbox.dir).unwrap();
        let json = serde_json::json!({ "workspace": { "current_dir": dir } }).to_string();
        let input = testing::input(&json);
        let config = Config::default();
        let ctx = Ctx::new(&input, &config, &sandbox.env);
        assert_eq!(
            render(&ctx, &widget("pwd -P", 0)).map(PathBuf::from),
            Some(dir)
        );
    }

    #[cfg(unix)]
    #[test]
    fn command_is_told_where_the_real_config_file_is() {
        let mut sandbox = Sandbox::new("custom-config-dir", &[]);
        let print = widget(r#"printf '%s\n' "${STATUSRAIL_CONFIG_DIR-unset}""#, 0);
        assert_eq!(
            show(&sandbox, &print).as_deref(),
            Some("unset"),
            "no config file"
        );

        let real = sandbox.dir.join("dotfiles");
        fs::create_dir_all(&real).unwrap();
        fs::write(real.join("config.toml"), "").unwrap();
        let link = sandbox.dir.join("linked.toml");
        std::os::unix::fs::symlink(real.join("config.toml"), &link).unwrap();
        sandbox.env.config_path = link;
        assert_eq!(
            show(&sandbox, &print).map(PathBuf::from),
            Some(fs::canonicalize(&real).unwrap())
        );
    }

    #[test]
    fn output_is_reused_for_ttl_seconds() {
        let mut sandbox = Sandbox::new("custom-ttl", &[]);
        let (command, runs) = counted(&sandbox, "echo hi");
        let cached = widget(&command, 60);
        assert_eq!(show(&sandbox, &cached).as_deref(), Some("hi"));
        assert_eq!(show(&sandbox, &cached).as_deref(), Some("hi"));
        assert_eq!(run_count(&runs), 1);
        sandbox.env.now += TimeDelta::seconds(59);
        show(&sandbox, &cached);
        assert_eq!(run_count(&runs), 1);
        sandbox.env.now += TimeDelta::seconds(1);
        show(&sandbox, &cached);
        assert_eq!(run_count(&runs), 2);

        let uncached = widget(&command, 0);
        show(&sandbox, &uncached);
        show(&sandbox, &uncached);
        assert_eq!(run_count(&runs), 4);
    }

    #[test]
    fn empty_output_is_cached_too() {
        let sandbox = Sandbox::new("custom-empty", &[]);
        let (command, runs) = counted(&sandbox, "true");
        let widget = widget(&command, 60);
        assert_eq!(show(&sandbox, &widget), None);
        assert_eq!(show(&sandbox, &widget), None);
        assert_eq!(run_count(&runs), 1);
    }

    #[test]
    fn editing_the_command_drops_its_cache() {
        let sandbox = Sandbox::new("custom-edit", &[]);
        assert_eq!(
            show(&sandbox, &widget("echo old", 60)).as_deref(),
            Some("old")
        );
        assert_eq!(
            show(&sandbox, &widget("echo new", 60)).as_deref(),
            Some("new")
        );
        assert_eq!(
            show(&sandbox, &widget("exit 1", 60)),
            None,
            "another command's output is not a fallback"
        );
    }

    #[test]
    fn failing_command_keeps_the_last_good_output() {
        let mut sandbox = Sandbox::new("custom-fail", &[]);
        let flag = sandbox.dir.join("flag");
        let (command, runs) = counted(
            &sandbox,
            &format!("test -f '{}' && echo good", flag.display()),
        );
        let widget = widget(&command, 60);
        assert_eq!(show(&sandbox, &widget), None, "no output to fall back to");
        assert_eq!(show(&sandbox, &widget), None);
        assert_eq!(run_count(&runs), 1, "a failure is not retried within ttl");

        fs::write(&flag, "").unwrap();
        sandbox.env.now += TimeDelta::seconds(60);
        assert_eq!(show(&sandbox, &widget).as_deref(), Some("good"));
        fs::remove_file(&flag).unwrap();
        sandbox.env.now += TimeDelta::seconds(60);
        assert_eq!(show(&sandbox, &widget).as_deref(), Some("good"));
        assert_eq!(show(&sandbox, &widget).as_deref(), Some("good"));
        assert_eq!(run_count(&runs), 3);
    }

    #[test]
    fn missing_shell_command_hides_the_widget() {
        let sandbox = Sandbox::new("custom-missing", &[]);
        assert_eq!(
            show(&sandbox, &widget("no-such-command-statusrail", 0)),
            None
        );
    }

    #[test]
    fn slow_command_is_killed_at_the_timeout_with_its_children() {
        let sandbox = Sandbox::new("custom-timeout", &[]);
        let marker = sandbox.dir.join("survived");
        let mut widget = widget(
            &format!(
                "(sleep 1; touch '{}') & sleep 5; echo late",
                marker.display()
            ),
            0,
        );
        widget.timeout_ms = 200;
        let started = Instant::now();
        assert_eq!(show(&sandbox, &widget), None);
        let elapsed = started.elapsed();
        assert!(elapsed >= Duration::from_millis(200), "{elapsed:?}");
        assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
        thread::sleep(Duration::from_millis(1300));
        assert!(
            !marker.exists(),
            "a child of the command outlived the timeout"
        );
    }

    #[test]
    fn command_holding_stdout_open_in_the_background_times_out() {
        let sandbox = Sandbox::new("custom-background", &[]);
        let mut widget = widget("echo hi; sleep 5 &", 0);
        widget.timeout_ms = 200;
        let started = Instant::now();
        assert_eq!(show(&sandbox, &widget), None);
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn output_beyond_the_limit_is_discarded_without_blocking_the_command() {
        let sandbox = Sandbox::new("custom-large", &[]);
        let done = sandbox.dir.join("done");
        let command = format!("yes | head -n 200000; touch '{}'", done.display());
        assert_eq!(show(&sandbox, &widget(&command, 0)).as_deref(), Some("y"));
        assert!(done.exists(), "the command ran to its end");

        let long_line = show(&sandbox, &widget("printf '%05000d\\n' 0", 0)).unwrap();
        assert_eq!(long_line.len(), 4096);
    }

    #[test]
    fn when_path_gates_the_widget() {
        let sandbox = Sandbox::new("custom-when", &[]);
        let mut widget = widget("echo here", 0);
        widget.when_path = Some("~/tool/installed".to_owned());
        assert_eq!(show(&sandbox, &widget), None);
        fs::create_dir_all(sandbox.env.home.join("tool/installed")).unwrap();
        assert_eq!(show(&sandbox, &widget).as_deref(), Some("here"));
        widget.text = Some("fixed".to_owned());
        widget.when_path = Some(sandbox.dir.join("absent").display().to_string());
        assert_eq!(show(&sandbox, &widget), None);
    }

    #[test]
    fn fresh_requires_the_same_command_and_an_age_below_ttl() {
        let cached = Cached {
            command: fnv1a("echo a"),
            at: 100,
            text: "a".to_owned(),
        };
        let key = cached.command;
        assert_eq!(fresh(Some(&cached), key, 60, 159).as_deref(), Some("a"));
        assert_eq!(fresh(Some(&cached), key, 60, 160), None);
        assert_eq!(fresh(Some(&cached), key, 0, 100), None);
        assert_eq!(fresh(Some(&cached), key, 60, 99), None, "clock moved back");
        assert_eq!(fresh(Some(&cached), fnv1a("echo b"), 60, 101), None);
        assert_eq!(fresh(None, key, 60, 101), None);
        assert_eq!(fnv1a(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a("a"), 0xaf63_dc4c_8601_ec8c);
    }
}

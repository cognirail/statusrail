//! Black-box tests: run the built binary the way Claude Code does, with stdin JSON and a private home directory.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

static NEXT: AtomicU32 = AtomicU32::new(0);

struct Home {
    dir: PathBuf,
}

impl Home {
    fn new(name: &str) -> io::Result<Self> {
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "statusrail-cli-{name}-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(dir.join("home"))?;
        Ok(Self { dir })
    }

    fn config(&self) -> PathBuf {
        self.dir.join("config.toml")
    }

    /// Runs the binary with only the variables a status line needs, so the developer's own config cannot leak in.
    fn run(&self, args: &[&str], stdin: &str) -> io::Result<Output> {
        let mut child = Command::new(env!("CARGO_BIN_EXE_statusrail"))
            .args(args)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", self.dir.join("home"))
            .env("STATUSRAIL_CONFIG", self.config())
            .env("STATUSRAIL_CACHE_DIR", self.dir.join("cache"))
            .env("NO_COLOR", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        if let Some(mut pipe) = child.stdin.take() {
            pipe.write_all(stdin.as_bytes())?;
        }
        child.wait_with_output()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn write(path: &Path, content: &str) -> io::Result<()> {
    std::fs::write(path, content)
}

#[test]
fn empty_stdin_still_exits_zero_with_a_line() {
    let home = Home::new("empty").unwrap();
    let output = home.run(&[], "").unwrap();
    assert!(output.status.success());
    assert_eq!(
        text(&output.stdout).trim(),
        "statusrail: no session data on stdin"
    );
}

#[test]
fn broken_config_renders_with_defaults_and_says_what_to_run() {
    let home = Home::new("broken").unwrap();
    write(&home.config(), "lines = 3").unwrap();
    let output = home
        .run(&[], r#"{"model":{"display_name":"Opus 4.6"}}"#)
        .unwrap();
    assert!(output.status.success());
    let stdout = text(&output.stdout);
    assert!(stdout.contains("statusrail check"), "{stdout}");
    assert!(
        stdout.contains("Opus 4.6"),
        "defaults still render: {stdout}"
    );

    let check = home.run(&["check"], "").unwrap();
    assert_eq!(check.status.code(), Some(1));
    assert!(text(&check.stderr).contains("invalid config"));
}

#[test]
fn check_passes_on_a_valid_config_and_names_unknown_widgets() {
    let home = Home::new("check").unwrap();
    write(&home.config(), "lines = [[\"model\", \"spend\"]]\n").unwrap();
    assert!(home.run(&["check"], "").unwrap().status.success());

    write(&home.config(), "lines = [[\"model\", \"sped\"]]\n").unwrap();
    let check = home.run(&["check"], "").unwrap();
    assert_eq!(check.status.code(), Some(1));
    assert!(text(&check.stderr).contains("\"sped\""));
}

#[test]
fn layout_decides_order_and_line_breaks() {
    let home = Home::new("layout").unwrap();
    let config = "lines = [[\"b\", \"a\"], [\"c\"]]\n[general]\nseparator = \" | \"\n\
        [[custom]]\nid = \"a\"\ntext = \"A\"\n[[custom]]\nid = \"b\"\ntext = \"B\"\n[[custom]]\nid = \"c\"\ntext = \"C\"\n";
    write(&home.config(), config).unwrap();
    let output = home.run(&[], "{}").unwrap();
    assert_eq!(text(&output.stdout), "B | A\nC\n");
}

#[test]
fn setup_print_carries_the_configured_refresh_interval() {
    let home = Home::new("setup").unwrap();
    write(&home.config(), "[general]\nrefresh_interval = 2\n").unwrap();
    let output = home.run(&["setup", "--print"], "").unwrap();
    assert!(output.status.success());
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["statusLine"]["refreshInterval"], 2);
    assert_eq!(value["statusLine"]["type"], "command");
    assert!(
        value["statusLine"]["command"]
            .as_str()
            .unwrap()
            .contains("statusrail")
    );
}

#[test]
fn setup_writes_the_settings_file_it_is_pointed_at() {
    let home = Home::new("setup-write").unwrap();
    let settings = home.dir.join("settings.json");
    write(&settings, "{\"model\": \"opus\"}").unwrap();
    let output = home
        .run(
            &["setup", "--settings", &settings.display().to_string()],
            "",
        )
        .unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    let value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
    assert_eq!(value["model"], "opus");
    assert_eq!(value["statusLine"]["refreshInterval"], 5);
}

#[test]
fn setup_writes_nothing_when_it_does_not_understand_its_arguments() {
    let home = Home::new("setup-args").unwrap();
    let default_settings = home.dir.join("home").join(".claude").join("settings.json");
    let help = home.run(&["setup", "--help"], "").unwrap();
    assert!(help.status.success());
    assert!(text(&help.stdout).contains("--settings <path>"));
    for args in [
        &["setup", "--settings=/tmp/x.json"][..],
        &["setup", "--settings"],
    ] {
        let output = home.run(args, "").unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
    }
    assert!(!default_settings.exists());
}

#[test]
fn unknown_widget_in_the_layout_renders_the_rest_and_says_so() {
    let home = Home::new("typo").unwrap();
    write(&home.config(), "lines = [[\"model\", \"toknes\"]]\n").unwrap();
    let output = home
        .run(&[], r#"{"model":{"display_name":"Opus 4.6"}}"#)
        .unwrap();
    let stdout = text(&output.stdout);
    assert!(stdout.contains("Opus 4.6"), "{stdout}");
    assert!(stdout.contains("\"toknes\""), "{stdout}");
    assert!(stdout.contains("statusrail check"), "{stdout}");
}

#[test]
fn widgets_lists_the_catalog_and_unknown_commands_fail() {
    let home = Home::new("widgets").unwrap();
    let output = home.run(&["widgets"], "").unwrap();
    let catalog: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
    let ids: Vec<&str> = catalog
        .iter()
        .filter_map(|entry| entry["id"].as_str())
        .collect();
    for id in [
        "project",
        "context",
        "tokens",
        "spend",
        "integrations",
        "ponytail",
    ] {
        assert!(ids.contains(&id), "{id} missing from {ids:?}");
    }
    assert_eq!(home.run(&["nope"], "").unwrap().status.code(), Some(2));
    assert!(text(&home.run(&["--version"], "").unwrap().stdout).starts_with("statusrail "));
}

#[test]
fn a_new_session_shows_placeholders_until_there_is_data() {
    let home = Home::new("placeholders").unwrap();
    let lines = "lines = [[\"tasks\", \"tokens\", \"limits\"], [\"duration\"]]\n";
    let new_session =
        r#"{"session_id":"s1","transcript_path":"/nonexistent/s1.jsonl","rate_limits":null}"#;
    write(&home.config(), lines).unwrap();
    let shown = home.run(&[], new_session).unwrap();
    let shown = text(&shown.stdout);
    for expected in ["Tasks 0/0", "tok 0", "5h - · 7d -"] {
        assert!(shown.contains(expected), "{expected:?} missing: {shown}");
    }
    let hidden = "[tasks]\nplaceholder = \"\"\n[tokens]\nplaceholder = \"none yet\"\n[limits]\nplaceholder = \"\"\n";
    write(&home.config(), &format!("{lines}{hidden}")).unwrap();
    let shown = home.run(&[], new_session).unwrap();
    let shown = text(&shown.stdout);
    assert!(shown.contains("none yet"), "{shown}");
    assert!(!shown.contains("Tasks") && !shown.contains("5h"), "{shown}");
}

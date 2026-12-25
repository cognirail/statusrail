//! `install.sh` and the plugin wrapper, run for real against a fake `curl` that serves files from a directory.

use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BINARY: &str = env!("CARGO_BIN_EXE_statusrail");
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Records the URL (the last argument) and copies the file of that name to the path after `-o`.
const FAKE_CURL: &str = r#"#!/bin/sh
while [ $# -gt 1 ]; do
  [ "$1" = -o ] && out=$2
  shift
done
echo "$1" >> "$SERVED/requests"
cp "$SERVED/$(basename "$1")" "$out"
"#;

struct Sandbox {
    dir: PathBuf,
}

impl Sandbox {
    /// A release that serves `binary` for every platform, with a checksum file made from `listed`.
    fn new(name: &str, binary: &[u8], listed: &[u8]) -> io::Result<Self> {
        let dir =
            std::env::temp_dir().join(format!("statusrail-install-{name}-{}", std::process::id()));
        let sandbox = Self { dir };
        for sub in ["served", "path", "home"] {
            std::fs::create_dir_all(sandbox.dir.join(sub))?;
        }
        let curl = sandbox.dir.join("path/curl");
        std::fs::write(&curl, FAKE_CURL)?;
        std::fs::set_permissions(&curl, std::fs::Permissions::from_mode(0o755))?;

        let probe = sandbox.dir.join("listed");
        std::fs::write(&probe, listed)?;
        let sum = Command::new("sh")
            .args(["-c", "sha256sum \"$1\" 2>/dev/null || shasum -a 256 \"$1\""])
            .arg("sh")
            .arg(&probe)
            .output()?;
        let sum = text(&sum.stdout);
        let sum = sum.split_whitespace().next().unwrap_or_default();
        let mut sums = Vec::new();
        for target in [
            "aarch64-apple-darwin",
            "x86_64-apple-darwin",
            "aarch64-unknown-linux-musl",
            "x86_64-unknown-linux-musl",
        ] {
            let asset = format!("statusrail-{target}");
            std::fs::write(sandbox.dir.join("served").join(&asset), binary)?;
            sums.push(format!("{sum}  {asset}\n"));
        }
        std::fs::write(sandbox.dir.join("served/SHA256SUMS"), sums.concat())?;
        Ok(sandbox)
    }

    fn sh(&self, script: &str, args: &[&str]) -> io::Result<Output> {
        let path = std::env::var("PATH").unwrap_or_default();
        Command::new("sh")
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join(script))
            .args(args)
            .env(
                "PATH",
                format!("{}:{path}", self.dir.join("path").display()),
            )
            .env("HOME", self.dir.join("home"))
            .env("SERVED", self.dir.join("served"))
            .output()
    }

    fn requests(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.join("served/requests"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn bin(&self) -> PathBuf {
        self.dir.join("home/.local/bin")
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn file_names(dir: &Path) -> io::Result<Vec<String>> {
    std::fs::read_dir(dir)?
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect()
}

#[test]
fn installs_the_latest_release_by_default() {
    let binary = std::fs::read(BINARY).unwrap();
    let sandbox = Sandbox::new("latest", &binary, &binary).unwrap();
    let output = sandbox.sh("install.sh", &[]).unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(file_names(&sandbox.bin()).unwrap(), ["statusrail"]);
    assert_eq!(
        std::fs::read(sandbox.bin().join("statusrail")).unwrap(),
        binary
    );
    let requests = sandbox.requests();
    assert_eq!(requests.len(), 2, "{requests:?}");
    for url in requests {
        assert!(
            url.starts_with("https://github.com/cognirail/statusrail/releases/latest/download/"),
            "{url}"
        );
    }
}

#[test]
fn a_wrong_checksum_keeps_the_installed_binary() {
    let binary = std::fs::read(BINARY).unwrap();
    let sandbox = Sandbox::new("checksum", &binary, b"something else").unwrap();
    std::fs::create_dir_all(sandbox.bin()).unwrap();
    std::fs::write(sandbox.bin().join("statusrail"), "old").unwrap();
    let output = sandbox.sh("install.sh", &[]).unwrap();
    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("checksum mismatch"));
    assert_eq!(file_names(&sandbox.bin()).unwrap(), ["statusrail"]);
    assert_eq!(
        std::fs::read_to_string(sandbox.bin().join("statusrail")).unwrap(),
        "old"
    );
}

#[test]
fn a_failed_download_or_an_unlisted_asset_installs_nothing() {
    let binary = std::fs::read(BINARY).unwrap();
    let sandbox = Sandbox::new("missing", &binary, &binary).unwrap();
    let sums = sandbox.dir.join("served/SHA256SUMS");

    std::fs::write(&sums, "").unwrap();
    let output = sandbox.sh("install.sh", &[]).unwrap();
    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("does not list"));

    std::fs::remove_file(&sums).unwrap();
    let output = sandbox.sh("install.sh", &[]).unwrap();
    assert!(!output.status.success());
    assert!(text(&output.stderr).contains("cannot download"));

    assert_eq!(
        file_names(&sandbox.bin()).unwrap(),
        [] as [std::string::String; 0]
    );
}

#[test]
fn arguments_that_are_not_understood_download_nothing() {
    let sandbox = Sandbox::new("args", b"", b"").unwrap();
    for args in [&["--version"][..], &["--prefix", "/usr/local"]] {
        let output = sandbox.sh("install.sh", args).unwrap();
        assert!(!output.status.success(), "{args:?}");
    }
    assert_eq!(sandbox.requests(), [] as [std::string::String; 0]);
}

/// Also what keeps the versions in `Cargo.toml` and `plugin.json` equal: the wrapper asks for the latter.
#[test]
fn the_plugin_installs_its_own_version_once_and_passes_arguments_on() {
    let binary = std::fs::read(BINARY).unwrap();
    let sandbox = Sandbox::new("plugin", &binary, &binary).unwrap();
    let data = sandbox.dir.join("plugin data").display().to_string();
    for _ in 0..2 {
        let output = sandbox
            .sh("scripts/plugin-statusrail.sh", &[&data, "setup", "--print"])
            .unwrap();
        assert!(output.status.success(), "{}", text(&output.stderr));
        assert!(
            text(&output.stdout).contains("plugin data/bin/statusrail"),
            "{}",
            text(&output.stdout)
        );
    }
    let requests = sandbox.requests();
    assert_eq!(requests.len(), 2, "downloaded once: {requests:?}");
    for url in requests {
        assert!(
            url.contains(&format!("/releases/download/v{VERSION}/")),
            "{url}"
        );
    }
}

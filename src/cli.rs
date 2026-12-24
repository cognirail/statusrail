//! Command line entry: no arguments renders the status line from stdin; subcommands manage the configuration.

use std::io::{self, Write};
use std::process::ExitCode;
use std::time::{Duration, SystemTime};

use crate::config::Config;
use crate::env::Env;
use crate::input::Input;
use crate::render::{self, Mode};
use crate::{configure, setup, state, style, widgets};

const HELP: &str = "\
statusrail — a config-driven status line for Claude Code

Usage:
  statusrail              Render the status line from the JSON on stdin (what Claude Code runs)
  statusrail configure    Open the layout editor in your browser
  statusrail setup        Point Claude Code's statusLine setting at this binary
  statusrail check        Validate the config file
  statusrail widgets      List available widgets as JSON
  statusrail --version
";

/// Writes to stdout. A closed pipe is not an error for a status line, so the result is dropped.
pub fn out(text: &str) {
    let _ = writeln!(io::stdout(), "{text}");
}

/// Writes to stderr.
pub fn err(text: &str) {
    let _ = writeln!(io::stderr(), "{text}");
}

pub fn run(args: &[String]) -> ExitCode {
    let env = Env::from_process();
    let command = args.first().map(String::as_str);
    let rest = args.get(1..).unwrap_or_default();
    match command {
        None => render_stdin(&env),
        Some("configure") => configure::run(&env, rest),
        Some("setup") => setup::run(&env, rest),
        Some("check") => check(&env),
        Some("widgets") => {
            out(&serde_json::to_string_pretty(&widgets::catalog()).unwrap_or_default());
            ExitCode::SUCCESS
        }
        Some("--version" | "-V" | "version") => {
            out(concat!("statusrail ", env!("CARGO_PKG_VERSION")));
            ExitCode::SUCCESS
        }
        Some("--help" | "-h" | "help") => {
            out(HELP);
            ExitCode::SUCCESS
        }
        Some(other) => {
            err(&format!("statusrail: unknown command {other:?}\n\n{HELP}"));
            ExitCode::from(2)
        }
    }
}

/// Always exits 0: a failing status line command makes Claude Code show nothing at all.
fn render_stdin(env: &Env) -> ExitCode {
    let stdin = io::read_to_string(io::stdin()).unwrap_or_default();
    let paint = |color, text: &str| {
        if env.color {
            style::paint(color, text)
        } else {
            text.to_owned()
        }
    };
    let Ok(input) = Input::parse(&stdin) else {
        out(&paint(style::DIM, "statusrail: no session data on stdin"));
        return ExitCode::SUCCESS;
    };
    let loaded = Config::load(&env.config_path);
    let mut lines = vec![render::render(&input, &loaded.config, env, Mode::Live)];
    // A file that does not parse falls back to defaults; one that parses but names a widget that does not exist
    // renders the rest. Either way the user is told, or a typo would just make a widget vanish.
    let problem = match &loaded.error {
        Some(error) => Some(format!(
            "{} — using defaults",
            error.lines().next().unwrap_or_default()
        )),
        None => loaded.config.problems().into_iter().next(),
    };
    if let Some(problem) = problem {
        let notice = format!("⚠ statusrail: {problem}; run `statusrail check`");
        lines.push(paint(style::DANGER, &notice));
    }
    lines.retain(|line| !line.is_empty());
    out(&lines.join("\n"));
    // After the output, so housekeeping never delays what the user sees.
    let keep = Duration::from_secs(u64::from(loaded.config.spend.keep_days) * 24 * 60 * 60);
    let _ = state::prune(&env.cache_dir, keep, SystemTime::from(env.now));
    ExitCode::SUCCESS
}

fn check(env: &Env) -> ExitCode {
    let path = env.config_path.display();
    let problems = match Config::read(&env.config_path) {
        Ok(config) => config.problems(),
        Err(error) => vec![error.to_string()],
    };
    if problems.is_empty() {
        out(&format!("ok: {path}"));
        return ExitCode::SUCCESS;
    }
    for problem in &problems {
        err(&format!("{path}: {problem}"));
    }
    ExitCode::FAILURE
}

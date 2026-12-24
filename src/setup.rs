//! `statusrail setup`: writes Claude Code's `statusLine` setting. Stub.

use std::process::ExitCode;

use crate::cli;
use crate::env::Env;

pub fn run(_env: &Env, _args: &[String]) -> ExitCode {
    cli::err("statusrail setup: not built yet");
    ExitCode::FAILURE
}

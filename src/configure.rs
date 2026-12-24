//! `statusrail configure`: a local page for arranging widgets. Stub: the owner of this file replaces it.

use std::process::ExitCode;

use crate::cli;
use crate::env::Env;

pub fn run(_env: &Env, _args: &[String]) -> ExitCode {
    cli::err("statusrail configure: not built yet");
    ExitCode::FAILURE
}

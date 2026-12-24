//! Token usage and task counts read from the session's transcript files. Stub: the owner of this file replaces the
//! body of [`scan`]; the public types are the contract other modules compile against.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// Tokens of the four kinds the API bills.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_write: u64,
    pub cache_read: u64,
}

impl Usage {
    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_write + self.cache_read
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tasks {
    /// Tasks created and not deleted.
    pub total: u64,
    pub completed: u64,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Scan {
    /// Usage of the main agent.
    pub main: Usage,
    /// Usage of all subagents (including workflow agents), each API message counted once.
    pub sub: Usage,
    pub tasks: Tasks,
    /// False while a large transcript is still being read in slices across renders; totals are then a lower bound.
    pub caught_up: bool,
}

/// Reads what was appended to the session's transcripts since the last render and returns the running totals.
///
/// `transcript` is the main `<session>.jsonl`; subagent files live under the sibling `<session>/subagents/` directory.
/// `state_file` keeps byte offsets and totals between renders.
pub fn scan(_transcript: &Path, _state_file: &Path) -> Scan {
    Scan::default()
}

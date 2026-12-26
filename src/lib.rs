//! statusrail: a config-driven status line for Claude Code.
//!
//! Data flow: stdin JSON ([`input`]) + TOML config ([`config`]) → [`render`] runs every widget named in the layout
//! ([`widgets`], [`integrations`]) → lines on stdout. Everything a widget may read from the machine goes through
//! [`env::Env`], so tests never touch the real home directory.

pub mod cli;
pub mod config;
pub mod configure;
pub mod env;
pub mod format;
pub mod input;
pub mod integrations;
pub mod render;
pub mod settings;
pub mod setup;
pub mod state;
pub mod style;
#[cfg(test)]
pub mod testing;
pub mod transcript;
pub mod widgets;

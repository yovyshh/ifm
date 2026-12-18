#![forbid(unsafe_code)]
//! Headless core engine for ifm.

pub mod analyze;
pub mod classify;
pub mod config;
pub mod detect;
pub mod doctor;
pub mod execute;
pub mod plan;
pub mod progress;
pub mod query;
pub mod recover;
pub mod scan;
pub mod util;

pub use ifm_store::Connection;
pub use util::AppError;

use std::path::{Path, PathBuf};

/// Resolve the default database path from the environment (read-only).
pub fn default_db_path() -> PathBuf {
    let local = std::env::var("LOCALAPPDATA").ok();
    let home = std::env::var("USERPROFILE")
        .ok()
        .or_else(|| std::env::var("HOME").ok());
    ifm_core::default_db_path(local.as_deref(), home.as_deref())
}

/// Open (creating if needed) the SQLite WAL database with schema migrations.
pub fn open_database(path: &Path) -> Result<Connection, AppError> {
    ifm_store::open_wal(path).map_err(AppError::from)
}

/// Exit code helper for CLI errors.
pub fn exit_code(err: &AppError) -> u8 {
    err.code
}

#![forbid(unsafe_code)]
//! SQLite WAL access layer for ifm (all database connections go through this crate).

pub use rusqlite::{
    self, Connection, Error as SqlError, OptionalExtension, Result as SqlResult, params,
};

use std::path::Path;

const INIT_SQL: &str = include_str!("../migrations/001_init.sql");

/// Return the bundled SQLite library version string, e.g. `3.50.2`.
pub fn sqlite_version() -> &'static str {
    rusqlite::version()
}

/// Return the bundled SQLite version as `[major, minor, patch]`.
pub fn sqlite_version_info() -> [u32; 3] {
    let n = rusqlite::version_number() as u32;
    [n / 1_000_000, (n / 1_000) % 1_000, n % 1_000]
}

/// Open a read-write connection configured with the mandatory WAL PRAGMAs.
pub fn open_wal(path: &Path) -> SqlResult<Connection> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "FULL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "busy_timeout", 5000)?;
    conn.pragma_update(None, "wal_autocheckpoint", 1000)?;
    migrate(&conn)?;
    Ok(conn)
}

/// Apply the versioned schema migrations to a connection.
pub fn migrate(conn: &Connection) -> SqlResult<()> {
    let exists: Option<String> = conn
        .query_row(
            "SELECT name FROM sqlite_master WHERE type='table' AND name='schema_meta'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    if exists.is_none() {
        conn.execute_batch(INIT_SQL)?;
        conn.execute(
            "INSERT OR REPLACE INTO schema_meta(key, value) VALUES('schema_version', '1')",
            [],
        )?;
    }
    Ok(())
}

/// Open an in-memory connection with migrations applied (tests/read helpers).
pub fn open_in_memory() -> SqlResult<Connection> {
    let conn = Connection::open_in_memory()?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    migrate(&conn)?;
    Ok(conn)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_version_is_reported() {
        let version = sqlite_version();
        assert!(
            version.starts_with("3."),
            "unexpected sqlite version: {version}"
        );
        let info = sqlite_version_info();
        assert_eq!(format!("{}.{}.{}", info[0], info[1], info[2]), version);
    }

    #[test]
    fn version_parts_are_bounded() {
        let info = sqlite_version_info();
        assert!(info[0] >= 3);
        assert!(info[1] < 1000);
        assert!(info[2] < 1000);
    }

    #[test]
    fn migration_creates_schema_and_audit_trigger() {
        let conn = open_in_memory().unwrap();
        let tables: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type='table' AND name IN ('scans','files','plans','transactions','audit_log')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tables, 5);
        conn.execute(
            "INSERT INTO audit_log(ts, actor, event) VALUES('2026-01-01T00:00:00Z','test','x')",
            [],
        )
        .unwrap();
        assert!(
            conn.execute("UPDATE audit_log SET event='y' WHERE id=1", [])
                .is_err()
        );
        assert!(
            conn.execute("DELETE FROM audit_log WHERE id=1", [])
                .is_err()
        );
    }

    #[test]
    fn wal_pragmas_are_enabled_on_file_db() {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/tmp")
            .join(format!("store-wal-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = open_wal(&dir.join("ifm.db")).unwrap();
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode.to_lowercase(), "wal");
        let fk: i64 = conn
            .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
            .unwrap();
        assert_eq!(fk, 1);
    }
}

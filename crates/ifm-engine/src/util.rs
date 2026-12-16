//! Shared helpers: timestamps, IDs, hashing, JSON audit logging, errors.

use std::fmt::Display;
use std::fs::File;
use std::io::{self, Read};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use blake2::digest::consts::U32;
use blake2::{Blake2b, Digest};
use ifm_store::{Connection, params};
use sha2::Sha256;

/// Application error carrying an ifm CLI exit code.
#[derive(Debug, Clone)]
pub struct AppError {
    /// CLI exit code (2, 3, 4, 5, 6, 7, 10).
    pub code: u8,
    /// Human-readable message.
    pub message: String,
}

impl AppError {
    /// Construct an error with an explicit exit code.
    pub fn new(code: u8, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
    /// Usage/configuration error (exit 2).
    pub fn usage(message: impl Into<String>) -> Self {
        Self::new(2, message)
    }
    /// Safety block (exit 3).
    pub fn safety(message: impl Into<String>) -> Self {
        Self::new(3, message)
    }
    /// Not found (exit 4).
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(4, message)
    }
    /// Conflict (exit 5).
    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(5, message)
    }
    /// Recovery required (exit 6).
    pub fn recovery(message: impl Into<String>) -> Self {
        Self::new(6, message)
    }
    /// Optional AI unavailable (exit 7).
    pub fn ai_unavailable(message: impl Into<String>) -> Self {
        Self::new(7, message)
    }
    /// Internal error (exit 10).
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(10, message)
    }
}

impl Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}
impl std::error::Error for AppError {}

impl From<ifm_store::SqlError> for AppError {
    fn from(e: ifm_store::SqlError) -> Self {
        AppError::internal(format!("database error: {e}"))
    }
}
impl From<io::Error> for AppError {
    fn from(e: io::Error) -> Self {
        AppError::internal(format!("I/O error: {e}"))
    }
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Unique-ish prefixed identifier (scan_/plan_/tx_/prj_).
pub fn new_id(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}_{nanos:x}{n:x}")
}

/// Current UTC time formatted as ISO-8601 with `Z`.
pub fn now_utc() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    format_unix_utc(secs)
}

/// Format Unix seconds as UTC ISO-8601 (`YYYY-MM-DDTHH:MM:SSZ`).
pub fn format_unix_utc(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // Howard Hinnant civil_from_days
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// BLAKE2b-256 digest of bytes as lowercase hex.
pub fn blake2b_256_bytes(data: &[u8]) -> String {
    let mut hasher = Blake2b::<U32>::new();
    hasher.update(data);
    hex(&hasher.finalize())
}

/// BLAKE2b-256 digest of a file as lowercase hex.
pub fn blake2b_256_file(path: &std::path::Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Blake2b::<U32>::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

/// SHA-256 digest as lowercase hex.
pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex(&hasher.finalize())
}

/// Append one audit_log row (append-only enforced by DB triggers).
pub fn audit(conn: &Connection, actor: &str, event: &str, tx_id: Option<&str>, details_json: &str) {
    let _ = conn.execute(
        "INSERT INTO audit_log(ts, actor, event, tx_id, details_json) VALUES(?1,?2,?3,?4,?5)",
        params![now_utc(), actor, event, tx_id, details_json],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_known_utc_timestamp() {
        assert_eq!(format_unix_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_unix_utc(1_700_000_000), "2023-11-14T22:13:20Z");
    }

    #[test]
    fn blake2b_matches_known_vector() {
        assert_eq!(
            blake2b_256_bytes(b"abc"),
            "bddd813c634239723171ef3fee98579b94964e3bb1cb3e427262c8c068d52319"
        );
    }

    #[test]
    fn sha256_matches_known_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}

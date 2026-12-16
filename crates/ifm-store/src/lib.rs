#![forbid(unsafe_code)]
//! SQLite access layer for ifm (all database connections go through this crate).

/// Return the bundled SQLite library version string, e.g. `3.50.4`.
pub fn sqlite_version() -> &'static str {
    rusqlite::version()
}

/// Return the bundled SQLite version as `[major, minor, patch]`.
pub fn sqlite_version_info() -> [u32; 3] {
    let n = rusqlite::version_number() as u32;
    [n / 1_000_000, (n / 1_000) % 1_000, n % 1_000]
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
}

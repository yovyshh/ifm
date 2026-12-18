#![forbid(unsafe_code)]
//! Pure, I/O-free core constants, safety guards, and header parsers.

pub mod guard;
pub mod media;

use std::path::PathBuf;

/// Product / command name.
pub const APP_NAME: &str = "ifm";

/// Resolve the default SQLite database path from environment values.
///
/// Uses `<LOCALAPPDATA>/ifm/ifm.db` when available, otherwise
/// `<home>/AppData/Local/ifm/ifm.db`, otherwise the relative `ifm.db`.
pub fn default_db_path(local_app_data: Option<&str>, home_dir: Option<&str>) -> PathBuf {
    if let Some(local) = local_app_data {
        return PathBuf::from(local).join("ifm").join("ifm.db");
    }
    if let Some(home) = home_dir {
        return PathBuf::from(home)
            .join("AppData")
            .join("Local")
            .join("ifm")
            .join("ifm.db");
    }
    PathBuf::from("ifm.db")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_name_is_ifm() {
        assert_eq!(APP_NAME, "ifm");
    }

    #[test]
    fn db_path_uses_local_app_data_when_present() {
        let local = r"C:\Users\u\AppData\Local";
        assert_eq!(
            default_db_path(Some(local), Some(r"C:\Users\u")),
            PathBuf::from(local).join("ifm").join("ifm.db")
        );
    }

    #[test]
    fn db_path_falls_back_to_home() {
        assert_eq!(
            default_db_path(None, Some(r"C:\Users\u")),
            PathBuf::from(r"C:\Users\u")
                .join("AppData")
                .join("Local")
                .join("ifm")
                .join("ifm.db")
        );
    }

    #[test]
    fn db_path_falls_back_to_relative_when_no_env() {
        assert_eq!(default_db_path(None, None), PathBuf::from("ifm.db"));
    }
}

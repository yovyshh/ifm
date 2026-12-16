//! Read-only environment diagnostic report for `ifm doctor`.

use std::path::PathBuf;

use ifm_ai::{DEFAULT_TIMEOUT, OLLAMA_TAGS_URL, OllamaProbe, probe_ollama};
use ifm_core::default_db_path;
use ifm_platform::disk::{DEFAULT_DRIVE_ROOTS, free_space};
use ifm_platform::gpu::probe_gpu;
use ifm_platform::system::platform_info;
use serde::Serialize;

/// Doctor report schema version.
pub const REPORT_VERSION: u32 = 1;

/// Top-level read-only doctor report.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    /// Report schema version.
    pub report_version: u32,
    /// Operating system details.
    pub platform: PlatformSection,
    /// Application build details.
    pub ifm: IfmSection,
    /// Bundled SQLite details.
    pub sqlite: SqliteSection,
    /// Relevant local paths (reported only, never created).
    pub paths: PathsSection,
    /// Readable drive capacity details.
    pub drives: Vec<DriveSection>,
    /// Local Ollama probe result.
    pub ollama: OllamaProbe,
    /// Optional NVIDIA GPU details.
    pub gpu: Option<GpuSection>,
}

/// Operating system details.
#[derive(Debug, Clone, Serialize)]
pub struct PlatformSection {
    /// Operating system family.
    pub system: String,
    /// Major.minor release.
    pub release: String,
    /// Major.minor.build version.
    pub version: String,
    /// CPU architecture name.
    pub machine: String,
}

/// Application build details.
#[derive(Debug, Clone, Serialize)]
pub struct IfmSection {
    /// Cargo package version.
    pub version: String,
}

/// Bundled SQLite details.
#[derive(Debug, Clone, Serialize)]
pub struct SqliteSection {
    /// SQLite version string.
    pub version: String,
    /// SQLite version as major/minor/patch.
    pub version_info: [u32; 3],
}

/// Local path details reported by doctor.
#[derive(Debug, Clone, Serialize)]
pub struct PathsSection {
    /// Default database path (reported only; never created).
    pub db_path: String,
    /// Value of `LOCALAPPDATA`, when set.
    pub local_app_data: Option<String>,
    /// Current working directory.
    pub cwd: String,
}

/// Capacity details for one drive root.
#[derive(Debug, Clone, Serialize)]
pub struct DriveSection {
    /// Drive root.
    pub root: String,
    /// Total bytes.
    pub total_bytes: u64,
    /// Used bytes.
    pub used_bytes: u64,
    /// Free bytes.
    pub free_bytes: u64,
}

/// Optional GPU details.
#[derive(Debug, Clone, Serialize)]
pub struct GpuSection {
    /// GPU product name.
    pub name: String,
    /// Installed memory string from `nvidia-smi`.
    pub memory_total: String,
    /// Driver version string.
    pub driver_version: String,
}

impl From<ifm_platform::gpu::GpuInfo> for GpuSection {
    fn from(gpu: ifm_platform::gpu::GpuInfo) -> Self {
        Self {
            name: gpu.name,
            memory_total: gpu.memory_total,
            driver_version: gpu.driver_version,
        }
    }
}

/// Collect a read-only diagnostic report from the current environment.
pub fn collect_report() -> Report {
    let local_app_data = std::env::var("LOCALAPPDATA").ok();
    let home = std::env::var("USERPROFILE")
        .ok()
        .or_else(|| std::env::var("HOME").ok());
    let db_path = default_db_path(local_app_data.as_deref(), home.as_deref())
        .to_string_lossy()
        .into_owned();
    let cwd = std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .to_string_lossy()
        .into_owned();
    let platform = platform_info();
    let drives = DEFAULT_DRIVE_ROOTS
        .iter()
        .filter_map(|root| free_space(root).map(|usage| (root, usage)))
        .map(|(root, usage)| DriveSection {
            root: (*root).to_string(),
            total_bytes: usage.total_bytes,
            used_bytes: usage.used_bytes,
            free_bytes: usage.free_bytes,
        })
        .collect();
    Report {
        report_version: REPORT_VERSION,
        platform: PlatformSection {
            system: platform.system,
            release: platform.release,
            version: platform.version,
            machine: platform.machine,
        },
        ifm: IfmSection {
            version: env!("CARGO_PKG_VERSION").to_string(),
        },
        sqlite: SqliteSection {
            version: ifm_store::sqlite_version().to_string(),
            version_info: ifm_store::sqlite_version_info(),
        },
        paths: PathsSection {
            db_path,
            local_app_data,
            cwd,
        },
        drives,
        ollama: probe_ollama(OLLAMA_TAGS_URL, DEFAULT_TIMEOUT),
        gpu: probe_gpu().map(GpuSection::from),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collect_report_has_expected_shape() {
        let report = collect_report();
        assert_eq!(report.report_version, REPORT_VERSION);
        assert_eq!(report.report_version, 1);
        assert_eq!(report.platform.system, "Windows");
        assert!(!report.ifm.version.is_empty());
        assert!(report.sqlite.version.starts_with("3."));
        let info = report.sqlite.version_info;
        assert_eq!(
            format!("{}.{}.{}", info[0], info[1], info[2]),
            report.sqlite.version
        );
        assert!(report.paths.db_path.ends_with("ifm.db"));
        assert!(!report.paths.cwd.is_empty());
        assert_eq!(report.ollama.url, ifm_ai::OLLAMA_TAGS_URL);
        let json = serde_json::to_value(&report).expect("report serializes");
        assert_eq!(json["report_version"], 1);
        assert!(json.get("platform").is_some());
        assert!(json.get("drives").is_some());
        assert!(json.get("gpu").is_some());
    }
}

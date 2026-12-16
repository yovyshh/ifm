//! Operating system information probe.

use std::mem::size_of;

use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;

/// Operating system information reported by the doctor command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformInfo {
    /// Operating system family, e.g. `Windows`.
    pub system: String,
    /// Major.minor release, e.g. `10.0`.
    pub release: String,
    /// Major.minor.build version.
    pub version: String,
    /// CPU architecture name, e.g. `AMD64`.
    pub machine: String,
}

/// Query operating system and CPU architecture information.
pub fn platform_info() -> PlatformInfo {
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    let status = unsafe { RtlGetVersion(&mut info) };
    let (release, version) = if status == 0 {
        (
            format!("{}.{}", info.dwMajorVersion, info.dwMinorVersion),
            format!(
                "{}.{}.{}",
                info.dwMajorVersion, info.dwMinorVersion, info.dwBuildNumber
            ),
        )
    } else {
        ("unknown".to_string(), "unknown".to_string())
    };
    PlatformInfo {
        system: "Windows".to_string(),
        release,
        version,
        machine: machine_name(),
    }
}

fn machine_name() -> String {
    match std::env::consts::ARCH {
        "x86_64" => "AMD64".to_string(),
        "x86" => "x86".to_string(),
        "aarch64" => "ARM64".to_string(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_windows_and_architecture() {
        let info = platform_info();
        assert_eq!(info.system, "Windows");
        assert!(!info.machine.is_empty());
    }

    #[test]
    fn reports_real_nt_version() {
        let info = platform_info();
        assert_eq!(info.release, "10.0");
        assert!(
            info.version.starts_with("10.0."),
            "version: {}",
            info.version
        );
    }
}

//! NVIDIA GPU probe via `nvidia-smi`.

use std::io::Read;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const NVIDIA_SMI_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_OUTPUT_BYTES: u64 = 1024 * 1024;

/// GPU information reported by `nvidia-smi`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuInfo {
    /// GPU product name.
    pub name: String,
    /// Installed memory as printed by `nvidia-smi`, e.g. `12227 MiB`.
    pub memory_total: String,
    /// Driver version string.
    pub driver_version: String,
}

pub(crate) fn parse_nvidia_smi_line(line: &str) -> Option<GpuInfo> {
    let parts: Vec<&str> = line.split(',').map(str::trim).collect();
    if parts.len() != 3 || parts.iter().any(|part| part.is_empty()) {
        return None;
    }
    Some(GpuInfo {
        name: parts[0].to_string(),
        memory_total: parts[1].to_string(),
        driver_version: parts[2].to_string(),
    })
}

/// Probe the local NVIDIA GPU, returning `None` if `nvidia-smi` is unavailable,
/// malformed, or exceeds the timeout.
pub fn probe_gpu() -> Option<GpuInfo> {
    let mut cmd = Command::new("nvidia-smi");
    cmd.args([
        "--query-gpu=name,memory.total,driver_version",
        "--format=csv,noheader",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let mut child = cmd.spawn().ok()?;
    let stdout = child.stdout.take()?;
    let reader = thread::spawn(move || {
        let mut buf = String::new();
        let mut limited = stdout.take(MAX_OUTPUT_BYTES);
        let _ = limited.read_to_string(&mut buf);
        buf
    });
    let deadline = Instant::now() + NVIDIA_SMI_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let output = reader.join().ok()?;
                if !status.success() {
                    return None;
                }
                return output
                    .lines()
                    .map(str::trim)
                    .find(|line| !line.is_empty())
                    .and_then(parse_nvidia_smi_line);
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = reader.join();
                    return None;
                }
                thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nvidia_smi_csv_line() {
        let gpu = parse_nvidia_smi_line("NVIDIA GeForce RTX 5070, 12227 MiB, 610.88").unwrap();
        assert_eq!(gpu.name, "NVIDIA GeForce RTX 5070");
        assert_eq!(gpu.memory_total, "12227 MiB");
        assert_eq!(gpu.driver_version, "610.88");
    }

    #[test]
    fn rejects_malformed_nvidia_smi_lines() {
        assert!(parse_nvidia_smi_line("").is_none());
        assert!(parse_nvidia_smi_line("only-a-name").is_none());
        assert!(parse_nvidia_smi_line("GPU, , 610.88").is_none());
    }
}

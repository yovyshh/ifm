//! Disk capacity probes.

/// Default drive roots reported by the doctor command.
pub const DEFAULT_DRIVE_ROOTS: [&str; 2] = [r"C:\", r"D:\"];

/// Capacity information for one drive root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskUsage {
    /// Drive root as reported, e.g. `C:\`.
    pub root: String,
    /// Total bytes on the volume.
    pub total_bytes: u64,
    /// Bytes currently in use (total minus total free).
    pub used_bytes: u64,
    /// Bytes available to the caller.
    pub free_bytes: u64,
}

/// Query capacity information for a drive root.
pub fn free_space(root: &str) -> Option<DiskUsage> {
    let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
    let mut free_available = 0u64;
    let mut total = 0u64;
    let mut total_free = 0u64;
    let ok = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_available,
            &mut total,
            &mut total_free,
        )
    };
    if ok == 0 {
        return None;
    }
    Some(DiskUsage {
        root: root.to_string(),
        total_bytes: total,
        used_bytes: total.saturating_sub(total_free),
        free_bytes: free_available,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_drive_is_readable() {
        let usage = free_space(r"C:\").expect("system drive should be readable");
        assert!(usage.total_bytes > 0);
        assert!(usage.used_bytes <= usage.total_bytes);
        assert!(usage.free_bytes <= usage.total_bytes);
        assert_eq!(usage.root, r"C:\");
    }

    #[test]
    fn empty_root_returns_none() {
        assert!(free_space("").is_none());
    }
}

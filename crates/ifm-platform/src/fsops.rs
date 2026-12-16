//! Read-only metadata helpers and raw mutation primitives for ifm.
//!
//! Only the engine executor/rollback modules may call the mutating functions.

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Storage::FileSystem::{DeleteFileW, MoveFileExW};

const FILE_ATTRIBUTE_READONLY: u32 = 0x1;
const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const FILE_ATTRIBUTE_OFFLINE: u32 = 0x1000;
const FILE_ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x40000;
const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x400000;
const MOVEFILE_WRITE_THROUGH: u32 = 0x8;

/// Metadata captured read-only for one filesystem entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFacts {
    /// Original path.
    pub path: PathBuf,
    /// Display name.
    pub name: String,
    /// File size in bytes (0 for directories).
    pub size: u64,
    /// Last write time in 100ns ticks since 1601.
    pub mtime_ns: i64,
    /// Creation time in 100ns ticks since 1601.
    pub ctime_ns: Option<i64>,
    /// Win32 file attribute bits.
    pub attributes: u32,
    /// Whether the entry is a directory.
    pub is_dir: bool,
    /// Whether the entry is a reparse point / junction / symlink.
    pub is_reparse: bool,
    /// Whether the entry is a cloud placeholder (recall on open/data access).
    pub is_placeholder: bool,
    /// Whether the entry is marked offline.
    pub is_offline: bool,
    /// Whether the entry is hidden or system.
    pub is_hidden: bool,
}

/// Errors returned by Win32 mutation primitives.
#[derive(Debug)]
pub enum MoveError {
    /// Source or destination path does not exist.
    Gone,
    /// Destination already exists; no overwrite occurred.
    AlreadyExists,
    /// Access denied or sharing violation.
    Denied,
    /// Cross-volume rename refused.
    OtherDrive,
    /// Windows error code with message.
    Windows(u32, String),
    /// IO error from our own copy/temp file.
    Io(io::Error),
}

impl std::fmt::Display for MoveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MoveError::Gone => write!(f, "source or destination path does not exist"),
            MoveError::AlreadyExists => write!(f, "destination already exists"),
            MoveError::Denied => write!(f, "access denied or file is locked"),
            MoveError::OtherDrive => write!(f, "cannot rename across volumes"),
            MoveError::Windows(code, msg) => write!(f, "Win32 error {code}: {msg}"),
            MoveError::Io(e) => write!(f, "IO error: {e}"),
        }
    }
}

impl std::error::Error for MoveError {}

/// Inspect one path without following reparse points or opening file contents.
pub fn inspect_path(path: &Path) -> io::Result<FileFacts> {
    let meta = fs::symlink_metadata(path)?;
    let attributes = meta.file_attributes();
    let is_reparse = attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0;
    let is_placeholder =
        attributes & (FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS) != 0;
    let is_offline = attributes & FILE_ATTRIBUTE_OFFLINE != 0;
    let name = path
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or("")
        .to_string();
    let size = if meta.is_dir() { 0 } else { meta.file_size() };
    Ok(FileFacts {
        path: path.to_path_buf(),
        name,
        size,
        mtime_ns: meta.last_write_time() as i64,
        ctime_ns: Some(meta.creation_time() as i64),
        attributes,
        is_dir: meta.is_dir() && !is_reparse,
        is_reparse,
        is_placeholder,
        is_offline,
        is_hidden: attributes
            & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM | FILE_ATTRIBUTE_READONLY)
            != 0,
    })
}

/// List direct children of a directory without descending into reparse points.
pub fn list_dir(path: &Path) -> io::Result<Vec<FileFacts>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let child = entry.path();
        match inspect_path(&child) {
            Ok(facts) => entries.push(facts),
            Err(_) => continue,
        }
    }
    entries.sort_by(|a, b| {
        a.path
            .to_string_lossy()
            .to_lowercase()
            .cmp(&b.path.to_string_lossy().to_lowercase())
    });
    Ok(entries)
}

/// Normalize a path for case-insensitive lookup in SQLite (collapses `.` and `..`).
pub fn path_norm(path: &str) -> String {
    let s = path.replace('/', "\\").to_lowercase();
    let mut parts: Vec<&str> = Vec::new();
    let mut prefix = String::new();
    let rest = if let Some(unc) = s.strip_prefix("\\\\") {
        // UNC: keep leading \\server\share as prefix-ish by preserving double slash marker.
        prefix.push_str("\\\\");
        unc
    } else {
        s.as_str()
    };
    for comp in rest.split('\\') {
        match comp {
            "" | "." => continue,
            ".." => {
                if parts.len() > 1 {
                    parts.pop();
                }
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        return String::new();
    }
    let mut joined = parts.join("\\");
    if !prefix.is_empty() {
        joined = format!("{prefix}{joined}");
    }
    if parts.len() == 1 && parts[0].ends_with(':') {
        joined.push('\\');
    }
    joined
}

/// Lowercase extension including the leading dot; empty when absent.
pub fn ext_of(name: &str) -> String {
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return String::new();
    };
    if stem.is_empty() || ext.is_empty() {
        return String::new();
    }
    format!(".{}", ext.to_lowercase())
}

/// True when both paths are on the same drive letter / volume prefix.
pub fn same_volume(a: &str, b: &str) -> bool {
    let a = a.replace('/', "\\");
    let b = b.replace('/', "\\");
    let (Some(pa), Some(pb)) = (drive_prefix(&a), drive_prefix(&b)) else {
        return false;
    };
    pa.eq_ignore_ascii_case(pb)
}

fn drive_prefix(path: &str) -> Option<&str> {
    let bytes = path.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        Some(&path[..2])
    } else {
        None
    }
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn last_error_msg() -> (u32, String) {
    let code = unsafe { GetLastError() };
    let msg = io::Error::from_raw_os_error(code as i32).to_string();
    (code, msg)
}

/// Copy `src` into a new file at `dst` (must not exist), then flush to disk.
pub fn copy_new_file_synced(src: &Path, dst: &Path) -> Result<u64, MoveError> {
    let mut input = File::open(src).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => MoveError::Gone,
        io::ErrorKind::PermissionDenied => MoveError::Denied,
        _ => MoveError::Io(e),
    })?;
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dst)
        .map_err(|e| match e.kind() {
            io::ErrorKind::AlreadyExists => MoveError::AlreadyExists,
            io::ErrorKind::PermissionDenied => MoveError::Denied,
            _ => MoveError::Io(e),
        })?;
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = input.read(&mut buf).map_err(MoveError::Io)?;
        if n == 0 {
            break;
        }
        output.write_all(&buf[..n]).map_err(MoveError::Io)?;
        total += n as u64;
    }
    output.sync_all().map_err(MoveError::Io)?;
    Ok(total)
}

/// Atomic same-volume rename that never replaces an existing destination.
pub fn move_no_replace(src: &Path, dst: &Path) -> Result<(), MoveError> {
    let s = wide(src);
    let d = wide(dst);
    let ok = unsafe { MoveFileExW(s.as_ptr(), d.as_ptr(), MOVEFILE_WRITE_THROUGH) };
    if ok != 0 {
        return Ok(());
    }
    let (code, msg) = last_error_msg();
    Err(match code {
        2 | 3 => MoveError::Gone,
        5 | 32 | 33 => MoveError::Denied,
        17 => MoveError::OtherDrive,
        80 | 183 => MoveError::AlreadyExists,
        _ => MoveError::Windows(code, msg),
    })
}

/// Delete a file using Win32 `DeleteFileW`; reserved for verified journaled removals.
pub fn remove_file_strict(path: &Path) -> Result<(), MoveError> {
    let p = wide(path);
    let ok = unsafe { DeleteFileW(p.as_ptr()) };
    if ok != 0 {
        return Ok(());
    }
    let (code, msg) = last_error_msg();
    Err(match code {
        2 | 3 => MoveError::Gone,
        5 | 32 | 33 => MoveError::Denied,
        _ => MoveError::Windows(code, msg),
    })
}

/// Create a directory and its parents.
pub fn ensure_dir(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)
}

/// True when the path currently exists (including reparse points).
pub fn path_exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

/// Read at most `limit` bytes of a file for read-only dependency analysis.
pub fn read_head(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    let mut out = Vec::new();
    file.take(limit as u64).read_to_end(&mut out)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[allow(clippy::disallowed_methods)]
    fn write_fixture(path: &Path, content: &[u8]) {
        fs::write(path, content).unwrap();
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/tmp")
            .join(format!("platform-{tag}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn path_norm_and_ext_are_deterministic() {
        assert_eq!(path_norm("C:/Data/Foo.TXT"), "c:\\data\\foo.txt");
        assert_eq!(ext_of("Photo.JPG"), ".jpg");
        assert_eq!(ext_of(".env"), "");
        assert_eq!(ext_of("README"), "");
        assert_eq!(ext_of("notes."), "");
    }

    #[test]
    fn same_volume_compares_drive_prefix() {
        assert!(same_volume(r"C:\a\b", r"c:\x\y"));
        assert!(!same_volume(r"C:\a", r"D:\a"));
        assert!(!same_volume(r"\\server\share\a", r"\\server\share\b"));
    }

    #[test]
    fn copy_new_file_refuses_overwrite() {
        let dir = temp_dir("copy");
        let src = dir.join("src.txt");
        let dst = dir.join("dst.txt");
        write_fixture(&src, b"hello");
        let n = copy_new_file_synced(&src, &dst).unwrap();
        assert_eq!(n, 5);
        assert!(matches!(
            copy_new_file_synced(&src, &dst),
            Err(MoveError::AlreadyExists)
        ));
    }

    #[test]
    fn sf_06_reparse_flag_is_detected_for_junction() {
        let dir = temp_dir("sf06");
        let target = dir.join("target");
        fs::create_dir_all(&target).unwrap();
        let link = dir.join("link");
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                link.to_str().unwrap(),
                target.to_str().unwrap(),
            ])
            .status()
            .unwrap();
        if !status.success() || !link.exists() {
            return;
        }
        let facts = inspect_path(&link).unwrap();
        assert!(facts.is_reparse);
        assert!(!facts.is_dir);
    }

    #[test]
    fn sf_07_move_no_replace_conflict_keeps_destination() {
        let dir = temp_dir("sf07");
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        write_fixture(&a, b"one");
        write_fixture(&b, b"two");
        assert!(matches!(
            move_no_replace(&a, &b),
            Err(MoveError::AlreadyExists)
        ));
        let mut buf = String::new();
        File::open(&b).unwrap().read_to_string(&mut buf).unwrap();
        assert_eq!(buf, "two");
        assert!(a.exists());
    }

    #[test]
    fn move_no_replace_same_volume_moves_file() {
        let dir = temp_dir("move");
        let a = dir.join("old.txt");
        let b = dir.join("new.txt");
        write_fixture(&a, b"payload");
        move_no_replace(&a, &b).unwrap();
        assert!(!a.exists());
        assert_eq!(fs::read(&b).unwrap(), b"payload");
    }

    #[test]
    fn remove_file_strict_removes_only_existing_file() {
        let dir = temp_dir("remove");
        let f = dir.join("gone.txt");
        let mut fh = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&f)
            .unwrap();
        writeln!(fh, "x").unwrap();
        remove_file_strict(&f).unwrap();
        assert!(!path_exists(&f));
        assert!(matches!(remove_file_strict(&f), Err(MoveError::Gone)));
    }
}

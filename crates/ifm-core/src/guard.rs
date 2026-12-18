//! Pure folder guards, filename safety checks, and bounded magic-byte sniffing.

/// Blocked Windows system path prefixes (lowercase, backslash-separated, without drive letter).
const BLOCKED_ROOT_PREFIXES: &[(&str, &str)] = &[
    ("\\windows", "system_windows"),
    ("\\program files", "system_program_files"),
    ("\\program files (x86)", "system_program_files_x86"),
    ("\\programdata", "system_programdata"),
    ("\\$recycle.bin", "system_recycle_bin"),
    ("\\system volume information", "system_volume_info"),
];

/// Blocked path segments anywhere in a path (lowercase).
const BLOCKED_SEGMENTS: &[(&str, &str)] = &[
    ("\\$recycle.bin\\", "system_recycle_bin"),
    ("\\system volume information\\", "system_volume_info"),
    ("\\windowsapps\\", "system_windowsapps"),
];

/// Windows reserved device base names.
const RESERVED_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Executable-like final extensions used in double-extension disguise checks.
const EXEC_EXTS: &[&str] = &[
    ".exe", ".scr", ".bat", ".cmd", ".com", ".pif", ".vbs", ".js", ".jse", ".wsf", ".hta", ".msi",
    ".ps1", ".lnk",
];

/// Benign-looking inner extensions often used to disguise executables.
const DOC_MEDIA_EXTS: &[&str] = &[
    ".pdf", ".doc", ".docx", ".xls", ".xlsx", ".ppt", ".pptx", ".txt", ".jpg", ".jpeg", ".png",
    ".mp4", ".mp3", ".zip",
];

/// Normalize a Windows path string for prefix/segment comparison without touching disk.
pub fn normalize_for_guard(path: &str) -> String {
    let mut s = path.trim().replace('/', "\\");
    if let Some(rest) = s.strip_prefix("\\\\?\\") {
        s = rest.to_string();
    }
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    s.to_ascii_lowercase()
}

/// Return a reason code if `path` falls inside a hard-blocked Windows system location.
pub fn blocked_system_path(path: &str) -> Option<&'static str> {
    let norm = normalize_for_guard(path);
    let after_drive = if norm.len() >= 2 && norm.as_bytes()[1] == b':' {
        &norm[2..]
    } else {
        norm.as_str()
    };
    for (prefix, reason) in BLOCKED_ROOT_PREFIXES {
        if after_drive == *prefix || after_drive.starts_with(&format!("{prefix}\\")) {
            return Some(reason);
        }
    }
    let padded = format!("{after_drive}\\");
    for (seg, reason) in BLOCKED_SEGMENTS {
        if padded.contains(seg) {
            return Some(reason);
        }
    }
    None
}

/// Check a filename for Unicode bidi overrides, reserved Windows names, trailing dot/space,
/// or disguised double extensions (e.g. `invoice.pdf.exe`).
pub fn suspicious_filename(name: &str) -> Option<&'static str> {
    if name.chars().any(|c| {
        matches!(
            c,
            '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}'
        )
    }) {
        return Some("bidi_override_name");
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Some("trailing_dot_or_space");
    }
    let lower = name.to_ascii_lowercase();
    let stem = lower.split('.').next().unwrap_or("");
    if RESERVED_NAMES.contains(&stem) {
        return Some("reserved_windows_name");
    }
    if let Some(last_dot) = lower.rfind('.') {
        let final_ext = &lower[last_dot..];
        if EXEC_EXTS.contains(&final_ext) {
            let before = &lower[..last_dot];
            if let Some(prev_dot) = before.rfind('.') {
                let inner_ext = &before[prev_dot..];
                if DOC_MEDIA_EXTS.contains(&inner_ext) {
                    return Some("disguised_double_extension");
                }
            }
        }
    }
    None
}

/// Identify common file formats from the leading bytes (bounded magic sniffing).
pub fn sniff_magic(head: &[u8]) -> Option<&'static str> {
    if head.len() >= 2 && &head[..2] == b"MZ" {
        return Some("pe_exe");
    }
    if head.len() >= 4 && &head[..4] == b"\x7FELF" {
        return Some("elf");
    }
    if head.len() >= 5 && &head[..5] == b"%PDF-" {
        return Some("pdf");
    }
    if head.len() >= 8 && &head[..8] == b"\x89PNG\r\n\x1A\n" {
        return Some("png");
    }
    if head.len() >= 3 && &head[..3] == b"\xFF\xD8\xFF" {
        return Some("jpeg");
    }
    if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        return Some("webp");
    }
    if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WAVE" {
        return Some("wav");
    }
    if head.len() >= 6 && (&head[..6] == b"GIF87a" || &head[..6] == b"GIF89a") {
        return Some("gif");
    }
    if head.len() >= 4 && (&head[..4] == b"PK\x03\x04" || &head[..4] == b"PK\x05\x06") {
        return Some("zip");
    }
    if head.len() >= 6 && &head[..6] == b"7z\xBC\xAF\x27\x1C" {
        return Some("7z");
    }
    if head.len() >= 7 && &head[..7] == b"Rar!\x1A\x07\x00" {
        return Some("rar");
    }
    if head.len() >= 2 && &head[..2] == b"\x1F\x8B" {
        return Some("gzip");
    }
    if head.len() >= 16 && &head[..16] == b"SQLite format 3\0" {
        return Some("sqlite");
    }
    if head.len() >= 7 && &head[..7] == b"BLENDER" {
        return Some("blend");
    }
    if head.len() >= 4 && &head[..4] == b"8BPS" {
        return Some("psd");
    }
    if head.len() >= 12 && &head[..4] == b"RIFX" && &head[8..12] == b"Egg!" {
        return Some("aep");
    }
    if head.len() >= 4 && &head[..4] == b"fLaC" {
        return Some("flac");
    }
    if head.len() >= 12 && &head[4..8] == b"ftyp" {
        return Some("mp4");
    }
    if head.len() >= 4 && &head[..4] == b"\x1A\x45\xDF\xA3" {
        return Some("mkv");
    }
    None
}

/// Return true if magic bytes reveal a Windows PE executable hiding under a non-binary extension.
pub fn is_disguised_executable(ext_lower: &str, magic: Option<&str>) -> bool {
    if magic != Some("pe_exe") {
        return false;
    }
    !matches!(
        ext_lower,
        ".exe" | ".dll" | ".sys" | ".ocx" | ".scr" | ".cpl" | ".drv" | ".efi" | ".pyd"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_windows_system_paths() {
        assert!(blocked_system_path(r"C:\Windows\System32").is_some());
        assert!(blocked_system_path(r"C:\Program Files\App").is_some());
        assert!(blocked_system_path(r"C:\Program Files (x86)\Game").is_some());
        assert!(blocked_system_path(r"C:\ProgramData\Foo").is_some());
        assert!(blocked_system_path(r"D:\$Recycle.Bin\S-1-5").is_some());
        assert!(blocked_system_path(r"C:\Users\Me\Downloads").is_none());
    }

    #[test]
    fn flags_suspicious_filenames() {
        assert_eq!(
            suspicious_filename("invoice.pdf.exe"),
            Some("disguised_double_extension")
        );
        assert_eq!(
            suspicious_filename("report\u{202E}fdp.exe"),
            Some("bidi_override_name")
        );
        assert_eq!(
            suspicious_filename("CON.txt"),
            Some("reserved_windows_name")
        );
        assert_eq!(
            suspicious_filename("trailing."),
            Some("trailing_dot_or_space")
        );
        assert_eq!(suspicious_filename("normal_report.pdf"), None);
    }

    #[test]
    fn detects_disguised_pe_executable() {
        let magic = sniff_magic(b"MZ\x90\x00\x03\x00");
        assert_eq!(magic, Some("pe_exe"));
        assert!(is_disguised_executable(".pdf", magic));
        assert!(!is_disguised_executable(".exe", magic));
    }
}

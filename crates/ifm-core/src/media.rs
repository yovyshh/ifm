//! Pure zero-I/O image header & metadata inspection for deterministic classification.

/// Basic image metadata parsed from bounded file header bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageInfo {
    /// Image format name (`png`, `jpeg`, `webp`, `gif`, `bmp`).
    pub format: &'static str,
    /// Pixel width.
    pub width: u32,
    /// Pixel height.
    pub height: u32,
    /// Whether EXIF camera metadata markers are present in the header.
    pub has_exif: bool,
}

/// Parse image dimensions and EXIF presence from a leading byte buffer (e.g. first 64 KiB).
pub fn parse_image_header(bytes: &[u8]) -> Option<ImageInfo> {
    if let Some(info) = parse_png(bytes) {
        return Some(info);
    }
    if let Some(info) = parse_jpeg(bytes) {
        return Some(info);
    }
    if let Some(info) = parse_gif(bytes) {
        return Some(info);
    }
    if let Some(info) = parse_bmp(bytes) {
        return Some(info);
    }
    if let Some(info) = parse_webp(bytes) {
        return Some(info);
    }
    None
}

fn parse_png(b: &[u8]) -> Option<ImageInfo> {
    if b.len() < 24 || &b[..8] != b"\x89PNG\r\n\x1A\n" || &b[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([b[16], b[17], b[18], b[19]]);
    let height = u32::from_be_bytes([b[20], b[21], b[22], b[23]]);
    let has_exif = b.windows(4).any(|w| w == b"eXIf");
    Some(ImageInfo {
        format: "png",
        width,
        height,
        has_exif,
    })
}

fn parse_jpeg(b: &[u8]) -> Option<ImageInfo> {
    if b.len() < 4 || b[0] != 0xFF || b[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut has_exif = false;
    while i + 4 <= b.len() {
        if b[i] != 0xFF {
            i += 1;
            continue;
        }
        while i < b.len() && b[i] == 0xFF {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        let marker = b[i];
        i += 1;
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if i + 2 > b.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([b[i], b[i + 1]]) as usize;
        if seg_len < 2 || i + seg_len > b.len() {
            // Check APP1 EXIF even if segment is truncated beyond our head buffer.
            if marker == 0xE1 && i + 8 <= b.len() && &b[i + 2..i + 8] == b"Exif\0\0" {
                has_exif = true;
            }
            break;
        }
        if marker == 0xE1 && seg_len >= 8 && &b[i + 2..i + 8] == b"Exif\0\0" {
            has_exif = true;
        }
        // SOF0, SOF1, SOF2, SOF3
        if matches!(marker, 0xC0..=0xC3) && seg_len >= 7 {
            height = u16::from_be_bytes([b[i + 3], b[i + 4]]) as u32;
            width = u16::from_be_bytes([b[i + 5], b[i + 6]]) as u32;
        }
        i += seg_len;
    }
    if width > 0 && height > 0 {
        Some(ImageInfo {
            format: "jpeg",
            width,
            height,
            has_exif,
        })
    } else if has_exif {
        Some(ImageInfo {
            format: "jpeg",
            width: 0,
            height: 0,
            has_exif: true,
        })
    } else {
        None
    }
}

fn parse_gif(b: &[u8]) -> Option<ImageInfo> {
    if b.len() < 10 || (&b[..6] != b"GIF87a" && &b[..6] != b"GIF89a") {
        return None;
    }
    let width = u16::from_le_bytes([b[6], b[7]]) as u32;
    let height = u16::from_le_bytes([b[8], b[9]]) as u32;
    Some(ImageInfo {
        format: "gif",
        width,
        height,
        has_exif: false,
    })
}

fn parse_bmp(b: &[u8]) -> Option<ImageInfo> {
    if b.len() < 26 || &b[..2] != b"BM" {
        return None;
    }
    let width = i32::from_le_bytes([b[18], b[19], b[20], b[21]]).unsigned_abs();
    let height = i32::from_le_bytes([b[22], b[23], b[24], b[25]]).unsigned_abs();
    Some(ImageInfo {
        format: "bmp",
        width,
        height,
        has_exif: false,
    })
}

fn parse_webp(b: &[u8]) -> Option<ImageInfo> {
    if b.len() < 30 || &b[..4] != b"RIFF" || &b[8..12] != b"WEBP" {
        return None;
    }
    let has_exif = b.windows(4).any(|w| w == b"EXIF");
    if &b[12..16] == b"VP8X" && b.len() >= 30 {
        let w = 1 + (b[24] as u32 | ((b[25] as u32) << 8) | ((b[26] as u32) << 16));
        let h = 1 + (b[27] as u32 | ((b[28] as u32) << 8) | ((b[29] as u32) << 16));
        return Some(ImageInfo {
            format: "webp",
            width: w,
            height: h,
            has_exif,
        });
    }
    None
}

/// Common desktop/mobile screen resolutions used as secondary cues for screenshots.
const SCREEN_RESOLUTIONS: &[(u32, u32)] = &[
    (1920, 1080),
    (2560, 1440),
    (3840, 2160),
    (1366, 768),
    (1280, 720),
    (2560, 1600),
    (3440, 1440),
    (1440, 900),
    (1600, 900),
];

/// Return true if filename strongly indicates a screenshot.
pub fn name_looks_like_screenshot(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("screenshot")
        || lower.starts_with("screen shot")
        || lower.starts_with("snip")
        || lower.starts_with("capture")
        || lower.contains("_screenshot")
        || lower.contains("screenshot_")
        || lower.contains("screenshot ")
}

/// Return true if filename strongly indicates a wallpaper.
pub fn name_looks_like_wallpaper(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("wallpaper") || lower.contains("wallhaven") || lower.contains("desktop_bg")
}

/// Return true if image dimensions match a standard desktop screen resolution.
pub fn is_screen_resolution(info: &ImageInfo) -> bool {
    SCREEN_RESOLUTIONS
        .iter()
        .any(|&(w, h)| info.width == w && info.height == h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_png_header() {
        let mut png = Vec::new();
        png.extend_from_slice(b"\x89PNG\r\n\x1A\n");
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&1920u32.to_be_bytes());
        png.extend_from_slice(&1080u32.to_be_bytes());
        let info = parse_image_header(&png).unwrap();
        assert_eq!(info.format, "png");
        assert_eq!((info.width, info.height), (1920, 1080));
        assert!(!info.has_exif);
        assert!(is_screen_resolution(&info));
    }

    #[test]
    fn parses_jpeg_with_exif_and_sof0() {
        let mut jpg = vec![0xFF, 0xD8];
        // APP1 EXIF segment
        jpg.extend_from_slice(&[0xFF, 0xE1, 0x00, 0x0A]);
        jpg.extend_from_slice(b"Exif\0\0\0\0");
        // SOF0 4000x3000
        jpg.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x0B, 0x08]);
        jpg.extend_from_slice(&3000u16.to_be_bytes());
        jpg.extend_from_slice(&4000u16.to_be_bytes());
        jpg.extend_from_slice(&[0x03, 0x01, 0x11, 0x00]);
        let info = parse_image_header(&jpg).unwrap();
        assert_eq!(info.format, "jpeg");
        assert_eq!((info.width, info.height), (4000, 3000));
        assert!(info.has_exif);
    }
}

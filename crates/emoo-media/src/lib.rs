#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFormat {
    Png,
    Jpeg,
    Gif,
    WebP,
    Avif,
    Svg,
    Unknown,
}

/// كشف نوع الصورة من البصمة الثنائية (Magic Bytes) لضمان الأمان والسرعة
pub fn sniff_image_format(bytes: &[u8]) -> ImageFormat {
    if bytes.len() >= 8 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        return ImageFormat::Png;
    }
    if bytes.len() >= 3 && bytes[0..3] == [0xFF, 0xD8, 0xFF] {
        return ImageFormat::Jpeg;
    }
    if bytes.len() >= 6 && (&bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a") {
        return ImageFormat::Gif;
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return ImageFormat::WebP;
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" && &bytes[8..12] == b"avif" {
        return ImageFormat::Avif;
    }
    let head = std::str::from_utf8(&bytes[..bytes.len().min(64)]).unwrap_or("");
    if head.trim_start().starts_with("<svg") {
        return ImageFormat::Svg;
    }
    ImageFormat::Unknown
}

/// كشف النصوص التي تحتاج تخطيطاً من اليمين إلى اليسار (Arabic / RTL BiDi)
pub fn contains_rtl_text(text: &str) -> bool {
    text.chars().any(|ch| {
        matches!(ch as u32,
            0x0600..=0x06FF | // Arabic
            0x0750..=0x077F | // Arabic Supplement
            0x08A0..=0x08FF | // Arabic Extended-A
            0xFB50..=0xFDFF | // Arabic Presentation Forms-A
            0xFE70..=0xFEFF | // Arabic Presentation Forms-B
            0x0590..=0x05FF   // Hebrew
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_png_webp_and_arabic_rtl() {
        assert_eq!(sniff_image_format(b"\x89PNG\r\n\x1a\n...."), ImageFormat::Png);
        assert_eq!(sniff_image_format(b"RIFF\x00\x00\x00\x00WEBP"), ImageFormat::WebP);
        assert!(contains_rtl_text("مرحباً بك في Emoo Browser"));
        assert!(!contains_rtl_text("Hello Emoo Browser"));
    }
}

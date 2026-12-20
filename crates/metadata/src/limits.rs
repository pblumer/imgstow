//! Limits for decoding untrusted media (SEC-01.3, threat model T-16).
//!
//! Decoders run as subprocesses with timeouts (see [`crate::process`]). Before
//! a full decode, the image size is read from the header alone, and images
//! whose pixel count or file size exceed these limits are not decoded at all:
//! a small file that expands to a huge raster ("decompression bomb") would
//! otherwise cost gigabytes of memory and minutes of CPU. Memory itself is not
//! capped per process (that needs platform-specific code); the pixel limit
//! bounds what a decoder is asked to produce.

use imgstow_domain::{MediaFormat, MediaKind};
use std::path::Path;

/// Largest image decoded for previews: 250 megapixels (large panoramas and
/// medium-format scans stay below; a 32-bit RGBA raster of this size is 1 GB).
pub const MAX_IMAGE_PIXELS: u64 = 250_000_000;
/// Largest image or RAW file decoded for previews.
pub const MAX_IMAGE_BYTES: u64 = 2 << 30;
/// Largest video frame FFmpeg may decode (8192 × 8192).
pub const MAX_VIDEO_PIXELS: u64 = 8192 * 8192;

/// Demuxers FFmpeg may use for a cataloged video: MP4/MOV, Matroska/WebM and
/// AVI (FFmpeg matches each name against its demuxers' name lists).
pub const VIDEO_DEMUXERS: &str = "mov,matroska,avi";

/// The input arguments (`-i` included) with which FFmpeg or ffprobe opens an
/// untrusted video: through the `file:` protocol only, so a name starting
/// with `-` or containing `:` is never an option or a URL and no playlist can
/// make FFmpeg open other files or the network, and only with the demuxers of
/// [`VIDEO_DEMUXERS`], so a file named `.mp4` whose content is a playlist, an
/// image or anything else is refused before it is parsed (VID-01.3, T-16).
pub fn ffmpeg_input(file: &Path) -> Vec<std::ffi::OsString> {
    let mut input = std::ffi::OsString::from("file:");
    input.push(file.as_os_str());
    ["-protocol_whitelist", "file", "-format_whitelist", VIDEO_DEMUXERS, "-i"]
        .into_iter()
        .map(std::ffi::OsString::from)
        .chain([input])
        .collect()
}

/// Environment for a libvips subprocess reading a file of `format`. Each
/// process uses at most two worker threads. Loaders that libvips marks as
/// untrusted (ImageMagick, SVG, JPEG 2000, PPM, CSV, …) are refused, so a
/// file whose name claims JPEG but whose content is, say, SVG is never
/// handed to them. RAW is the exception: libvips marks its only RAW loader
/// (LibRaw) untrusted too, so it stays allowed for RAW files (documented
/// residual risk, threat model T-16).
pub fn vips_env(format: MediaFormat) -> &'static [(&'static str, &'static str)] {
    match format.kind() {
        MediaKind::Raw => &[("VIPS_CONCURRENCY", "2")],
        _ => &[("VIPS_BLOCK_UNTRUSTED", "1"), ("VIPS_CONCURRENCY", "2")],
    }
}

/// Width and height from the file header alone (no pixel data is read), for
/// the formats the `imagesize` crate understands. `None` when unknown.
pub fn header_dimensions(path: &Path) -> Option<(u32, u32)> {
    let mut reader = std::io::BufReader::new(std::fs::File::open(path).ok()?);
    let size = imagesize::reader_size(&mut reader).ok()?;
    Some((u32::try_from(size.width).ok()?, u32::try_from(size.height).ok()?))
}

/// Why an image must not be decoded, or `None` when it is within the limits.
pub fn image_refusal(bytes: u64, dimensions: Option<(u32, u32)>, max_pixels: u64, max_bytes: u64) -> Option<String> {
    if bytes > max_bytes {
        return Some(format!(
            "the file is too large to preview safely ({} MB, limit {} MB)",
            bytes >> 20,
            max_bytes >> 20
        ));
    }
    let (w, h) = dimensions?;
    let pixels = u64::from(w) * u64::from(h);
    (pixels > max_pixels).then(|| {
        format!(
            "the image is too large to preview safely ({w} × {h} = {} MP, limit {} MP)",
            pixels / 1_000_000,
            max_pixels / 1_000_000
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_oversized_files_and_rasters() {
        assert!(image_refusal(10, Some((4000, 3000)), MAX_IMAGE_PIXELS, MAX_IMAGE_BYTES).is_none());
        assert!(image_refusal(10, None, MAX_IMAGE_PIXELS, MAX_IMAGE_BYTES).is_none());
        let bomb = image_refusal(1000, Some((60_000, 60_000)), MAX_IMAGE_PIXELS, MAX_IMAGE_BYTES).unwrap();
        assert!(bomb.contains("3600 MP"), "{bomb}");
        assert!(image_refusal(MAX_IMAGE_BYTES + 1, None, MAX_IMAGE_PIXELS, MAX_IMAGE_BYTES).is_some());
        // No overflow at the extremes.
        assert!(image_refusal(0, Some((u32::MAX, u32::MAX)), MAX_IMAGE_PIXELS, MAX_IMAGE_BYTES).is_some());
    }
}

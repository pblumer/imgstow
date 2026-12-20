//! Metadata extraction for imgstow.
//!
//! * Photos and RAW files: EXIF via kamadak-exif (in process, pure Rust). Pixel
//!   dimensions of JPEG, PNG and GIF come from the file header (in process,
//!   `imagesize`), with the orientation from EXIF, exactly as libvips reports them;
//!   other formats, and files whose content does not match their extension, use
//!   `vipsheader` (subprocess), because only libvips knows whether its decoder
//!   already applies the orientation (HEIF, RAW).
//! * Title, description, creator, copyright, keywords and rating: XMP and
//!   IPTC-IIM embedded in JPEG, PNG and WebP, and XMP sidecars (in process,
//!   see [`descriptive`]).
//! * Videos: `ffprobe` JSON (subprocess).
//!
//! Decoders for untrusted media run out of process; see [`process`].

pub mod descriptive;
pub mod exif;
pub mod limits;
pub mod motion;
pub mod probe;
pub mod process;
pub mod sidecar;

use async_trait::async_trait;
use imgstow_application::model::{DescriptiveMetadata, ExtractedMetadata, ToolStatus};
use imgstow_application::ports::MetadataReader;
use imgstow_application::{AppError, AppResult};
use imgstow_domain::{MediaFormat, MediaKind};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Paths of the external tools used for metadata.
#[derive(Debug, Clone)]
pub struct MetadataTools {
    pub vipsheader: PathBuf,
    pub ffprobe: PathBuf,
    pub timeout: Duration,
}

impl MetadataTools {
    /// Looks for bundled tools in `bundled_dir` first, then on `PATH`.
    pub fn discover(bundled_dir: Option<&Path>) -> Self {
        Self {
            vipsheader: process::find_tool("vipsheader", bundled_dir),
            ffprobe: process::find_tool("ffprobe", bundled_dir),
            timeout: Duration::from_secs(30),
        }
    }
}

/// [`MetadataReader`] backed by EXIF parsing, libvips and ffprobe.
#[derive(Debug, Clone)]
pub struct MediaMetadataReader {
    tools: MetadataTools,
}

impl MediaMetadataReader {
    pub fn new(tools: MetadataTools) -> Self {
        Self { tools }
    }

    /// Availability and version of the tools, for diagnostics.
    pub async fn tools(&self) -> Vec<ToolStatus> {
        let mut out = Vec::new();
        for (name, path, args) in [
            ("vipsheader", &self.tools.vipsheader, &["--version"][..]),
            ("ffprobe", &self.tools.ffprobe, &["-version"][..]),
        ] {
            out.push(match process::tool_version(path, args).await {
                Ok(version) => ToolStatus {
                    name: name.into(),
                    available: true,
                    version: Some(version),
                    detail: None,
                },
                Err(e) => ToolStatus {
                    name: name.into(),
                    available: false,
                    version: None,
                    detail: Some(e.to_string()),
                },
            });
        }
        out
    }

    async fn read_image(&self, file: &Path, format: MediaFormat) -> AppResult<ExtractedMetadata> {
        let mut metadata = ExtractedMetadata::default();

        let exif = if format.may_contain_exif() {
            let path = file.to_path_buf();
            tokio::task::spawn_blocking(move || exif::read_file(&path))
                .await
                .map_err(AppError::internal)?
                .map_err(|e| AppError::Unavailable(format!("the file could not be read: {e}")))?
        } else {
            None
        };

        let header = match in_process_header(file, format, exif.as_ref()).await {
            Some(header) => Some(header),
            None => {
                let vips_path = process::VipsPath::new(file)?;
                let args: Vec<OsString> = vec!["-a".into(), vips_path.path().as_os_str().to_owned()];
                let env = limits::vips_env(format);
                match process::run_with_env(&self.tools.vipsheader, &args, env, self.tools.timeout).await {
                    Ok(out) => Some(probe::parse_vipsheader(&String::from_utf8_lossy(&out.stdout))),
                    Err(e) => {
                        metadata
                            .warnings
                            .push(format!("image size could not be determined: {e}"));
                        None
                    }
                }
            }
        };

        if let Some(exif) = exif {
            metadata.capture_time = exif.capture_time;
            metadata.camera_make = exif.camera_make;
            metadata.camera_model = exif.camera_model;
            metadata.lens_model = exif.lens_model;
            metadata.gps = exif.gps;
            metadata.warnings.extend(exif.warnings);
            if header.is_none() {
                // Fallback without libvips: EXIF values describe the stored pixels.
                metadata.width = exif.width;
                metadata.height = exif.height;
                metadata.orientation = exif.orientation;
            }
        }
        if matches!(format, MediaFormat::Jpeg | MediaFormat::Png | MediaFormat::Webp) {
            let path = file.to_path_buf();
            let ((descriptive, warnings), motion) = tokio::task::spawn_blocking(move || {
                (
                    descriptive::read_embedded(&path, format),
                    motion::motion_video_bytes(&path, format),
                )
            })
            .await
            .map_err(AppError::internal)?;
            metadata.descriptive = descriptive;
            metadata.motion_video_bytes = motion;
            metadata.warnings.extend(warnings);
        }
        if let Some(header) = header {
            metadata.width = header.width;
            metadata.height = header.height;
            // libvips knows whether its decoder already applied the
            // orientation (HEIF, RAW) or whether it still has to be applied.
            metadata.orientation = header.orientation;
        }
        Ok(metadata)
    }

    async fn read_video(&self, file: &Path) -> AppResult<ExtractedMetadata> {
        let mut input = OsString::from("file:");
        input.push(file.as_os_str());
        let args: Vec<OsString> = ["-v", "error", "-print_format", "json", "-show_format", "-show_streams"]
            .into_iter()
            .map(OsString::from)
            .chain([input])
            .collect();
        let out = process::run(&self.tools.ffprobe, &args, self.tools.timeout).await?;
        let probe = probe::parse_ffprobe(&String::from_utf8_lossy(&out.stdout)).map_err(AppError::Unsupported)?;
        Ok(ExtractedMetadata {
            width: probe.width,
            height: probe.height,
            orientation: probe.orientation,
            capture_time: probe.capture_time,
            duration_ms: probe.duration_ms,
            gps: probe.gps,
            video_codec: probe.video_codec,
            audio_codec: probe.audio_codec,
            ..ExtractedMetadata::default()
        })
    }
}

/// Reads the stored pixel dimensions from the header of formats whose decoders in
/// libvips do not rotate (JPEG, PNG, GIF). The orientation still to be
/// applied is the EXIF orientation, which is what `vipsheader` reports for them.
/// Returns `None` when the content is another format than the extension says or
/// the header cannot be parsed; the caller then asks libvips.
async fn in_process_header(
    file: &Path,
    format: MediaFormat,
    exif: Option<&exif::ExifData>,
) -> Option<probe::VipsHeader> {
    let expected = match format {
        MediaFormat::Jpeg => imagesize::ImageType::Jpeg,
        MediaFormat::Png => imagesize::ImageType::Png,
        MediaFormat::Gif => imagesize::ImageType::Gif,
        // WebP is not listed: libvips reads its EXIF orientation, kamadak-exif does
        // not, so the result would differ (covered by `in_process_headers_match_libvips`).
        _ => return None,
    };
    let path = file.to_path_buf();
    let size = tokio::task::spawn_blocking(move || -> Option<imagesize::ImageSize> {
        let mut reader = std::io::BufReader::new(std::fs::File::open(&path).ok()?);
        let kind = imagesize::reader_type(&mut reader).ok()?;
        if kind != expected {
            return None;
        }
        std::io::Seek::rewind(&mut reader).ok()?;
        imagesize::reader_size(&mut reader).ok()
    })
    .await
    .ok()??;
    let width = u32::try_from(size.width).ok().filter(|w| *w > 0)?;
    let height = u32::try_from(size.height).ok().filter(|h| *h > 0)?;
    Some(probe::VipsHeader {
        width: Some(width),
        height: Some(height),
        orientation: exif.and_then(|e| e.orientation),
    })
}

#[async_trait]
impl MetadataReader for MediaMetadataReader {
    async fn read(&self, file: &Path, format: MediaFormat) -> AppResult<ExtractedMetadata> {
        match format.kind() {
            MediaKind::Video => self.read_video(file).await,
            MediaKind::Image | MediaKind::Raw => self.read_image(file, format).await,
        }
    }

    fn parse_sidecar(&self, xmp: &[u8]) -> AppResult<DescriptiveMetadata> {
        descriptive::parse_xmp(xmp).map_err(|e| AppError::Unsupported(format!("the XMP sidecar is not valid: {e}")))
    }

    fn merge_sidecar(
        &self,
        existing: Option<&[u8]>,
        marks: &imgstow_application::ports::SidecarMarks,
    ) -> AppResult<Vec<u8>> {
        sidecar::merge(existing, marks)
            .map_err(|e| AppError::Unsupported(format!("the existing sidecar is left as it is: {e}")))
    }
}

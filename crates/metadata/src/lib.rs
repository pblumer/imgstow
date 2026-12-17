//! Metadata extraction for imgstow.
//!
//! * Photos and RAW files: EXIF via kamadak-exif (in process, pure Rust) and
//!   pixel dimensions/orientation via `vipsheader` (subprocess).
//! * Videos: `ffprobe` JSON (subprocess).
//!
//! Decoders for untrusted media run out of process; see [`process`].

pub mod exif;
pub mod probe;
pub mod process;

use async_trait::async_trait;
use imgstow_application::model::{ExtractedMetadata, ToolStatus};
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

        let vips_path = process::VipsPath::new(file)?;
        let args: Vec<OsString> = vec!["-a".into(), vips_path.path().as_os_str().to_owned()];
        let header = match process::run(&self.tools.vipsheader, &args, self.tools.timeout).await {
            Ok(out) => Some(probe::parse_vipsheader(&String::from_utf8_lossy(&out.stdout))),
            Err(e) => {
                metadata
                    .warnings
                    .push(format!("image size could not be determined: {e}"));
                None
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

#[async_trait]
impl MetadataReader for MediaMetadataReader {
    async fn read(&self, file: &Path, format: MediaFormat) -> AppResult<ExtractedMetadata> {
        match format.kind() {
            MediaKind::Video => self.read_video(file).await,
            MediaKind::Image | MediaKind::Raw => self.read_image(file, format).await,
        }
    }
}

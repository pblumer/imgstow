//! Derivative rendering (thumbnails) for imgstow.
//!
//! Decoding of untrusted media happens in subprocesses (`vipsthumbnail`,
//! `ffmpeg`) with argument lists, timeouts and kill-on-drop; see
//! [`imgstow_metadata::process`]. A crashing or hanging decoder therefore
//! cannot take down the application. Originals are only read.
//!
//! * Photos (JPEG, PNG, WebP, TIFF, GIF, HEIF/AVIF): `vipsthumbnail`, which
//!   applies the EXIF orientation exactly once and strips metadata.
//! * RAW: `vipsthumbnail` through libvips' LibRaw-based `dcrawload`, where the
//!   installed libvips provides it. This is a decode for previews, not a RAW
//!   development; one camera per format is tested (ADR 0076).
//! * Video: one representative frame chosen by FFmpeg's `thumbnail` filter
//!   from the first frames, with the display rotation applied.

pub mod edit;
pub mod ppm;

use async_trait::async_trait;
use imgstow_application::model::ToolStatus;
use imgstow_application::photo_export::{PhotoEncoding, PhotoFormat};
use imgstow_application::ports::ThumbnailRenderer;
use imgstow_application::video::{VideoPreviewRequest, conversion_time_limit, progress_from_line};
use imgstow_application::video_export::{VideoFormat, VideoJob, VideoQuality, export_time_limit};
use imgstow_application::{AppError, AppResult};
use imgstow_domain::{MediaFormat, MediaKind};
use imgstow_metadata::limits;
use imgstow_metadata::probe;
use imgstow_metadata::process::{self, VipsPath};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// Largest picture the editor renders at full resolution: the pipeline holds
/// two 32-bit float RGB copies (about 1.5 GB at this size).
pub const EDIT_MAX_PIXELS: u64 = 64_000_000;
/// JPEG quality of edit previews.
const EDIT_PREVIEW_QUALITY: u8 = 88;

/// Smallest and largest accepted thumbnail edge in pixels.
pub const EDGE_RANGE: std::ops::RangeInclusive<u32> = 16..=4096;

#[derive(Debug, Clone)]
pub struct RenderTools {
    pub vipsthumbnail: PathBuf,
    /// Reads image headers when the size is not known in-process.
    pub vipsheader: PathBuf,
    /// Encodes edited pixels (`vips copy`).
    pub vips: PathBuf,
    pub ffmpeg: PathBuf,
    /// Checks converted videos (VID-01.3).
    pub ffprobe: PathBuf,
    pub timeout: Duration,
    /// Decode limits (SEC-01.3); see [`imgstow_metadata::limits`].
    pub max_image_pixels: u64,
    pub max_image_bytes: u64,
    /// Shortens the duration-based time limits of video conversions (preview
    /// and export) to at most this long; `None` keeps them.
    pub max_conversion_time: Option<Duration>,
}

impl RenderTools {
    /// Looks in `tools_dir` first, then for installed and shipped tools
    /// (see [`process::find_tool`]).
    pub fn discover(tools_dir: Option<&Path>) -> Self {
        Self {
            vipsthumbnail: process::find_tool("vipsthumbnail", tools_dir),
            vipsheader: process::find_tool("vipsheader", tools_dir),
            vips: process::find_tool("vips", tools_dir),
            ffmpeg: process::find_tool("ffmpeg", tools_dir),
            ffprobe: process::find_tool("ffprobe", tools_dir),
            timeout: Duration::from_secs(60),
            max_image_pixels: limits::MAX_IMAGE_PIXELS,
            max_image_bytes: limits::MAX_IMAGE_BYTES,
            max_conversion_time: None,
        }
    }
}

/// [`ThumbnailRenderer`] using libvips and FFmpeg subprocesses.
#[derive(Debug, Clone)]
pub struct MediaRenderer {
    tools: RenderTools,
    generator: String,
    /// Codecs the installed FFmpeg decodes in software; `None` when unknown.
    decoders: Option<std::collections::BTreeSet<String>>,
    /// Encoders of the installed FFmpeg; `None` when unknown.
    encoders: Option<std::collections::BTreeSet<String>>,
}

impl MediaRenderer {
    /// Detects tool versions; the generator string changes with them, which
    /// lets previously failed derivatives be retried after an upgrade.
    pub async fn detect(tools: RenderTools) -> Self {
        let vips = process::tool_version(&tools.vipsthumbnail, &["--version"])
            .await
            .unwrap_or_else(|_| "vips-missing".into());
        let ffmpeg = process::tool_version(&tools.ffmpeg, &["-version"])
            .await
            .ok()
            .and_then(|v| v.split_whitespace().nth(2).map(|v| format!("ffmpeg-{v}")))
            .unwrap_or_else(|| "ffmpeg-missing".into());
        let generator = format!("imgstow-media-1;{vips};{ffmpeg}");
        let args: Vec<OsString> = vec!["-hide_banner".into(), "-decoders".into()];
        let decoders = process::run(&tools.ffmpeg, &args, Duration::from_secs(10))
            .await
            .ok()
            .and_then(|out| probe::parse_ffmpeg_decoders(&String::from_utf8_lossy(&out.stdout)));
        let args: Vec<OsString> = vec!["-hide_banner".into(), "-encoders".into()];
        let encoders = process::run(&tools.ffmpeg, &args, Duration::from_secs(10))
            .await
            .ok()
            .and_then(|out| probe::parse_ffmpeg_encoders(&String::from_utf8_lossy(&out.stdout)));
        Self {
            tools,
            generator,
            decoders,
            encoders,
        }
    }

    /// A conversion's time limit within [`RenderTools::max_conversion_time`].
    fn capped(&self, limit: Duration) -> Duration {
        self.tools.max_conversion_time.map_or(limit, |cap| limit.min(cap))
    }

    /// Refuses images beyond the decode limits before any pixel is decoded:
    /// the size comes from the header (in-process, or `vipsheader`, which
    /// reads the header only).
    async fn check_image_limits(&self, file: &Path, format: MediaFormat, input: &VipsPath) -> AppResult<()> {
        let bytes = tokio::fs::metadata(file).await.map_err(AppError::internal)?.len();
        let path = file.to_path_buf();
        let mut dimensions = tokio::task::spawn_blocking(move || limits::header_dimensions(&path))
            .await
            .map_err(AppError::internal)?;
        if dimensions.is_none() && bytes <= self.tools.max_image_bytes {
            let args: Vec<OsString> = vec!["-a".into(), input.path().as_os_str().to_owned()];
            // A header that libvips cannot read fails the thumbnail below anyway.
            let env = limits::vips_env(format);
            if let Ok(out) = process::run_with_env(&self.tools.vipsheader, &args, env, self.tools.timeout).await {
                let header = probe::parse_vipsheader(&String::from_utf8_lossy(&out.stdout));
                dimensions = header.width.zip(header.height);
            }
        }
        match limits::image_refusal(
            bytes,
            dimensions,
            self.tools.max_image_pixels,
            self.tools.max_image_bytes,
        ) {
            Some(reason) => Err(AppError::Unsupported(reason)),
            None => Ok(()),
        }
    }

    async fn render_image(&self, file: &Path, format: MediaFormat, max_edge: u32, output: &Path) -> AppResult<()> {
        let input = VipsPath::new(file)?;
        self.check_image_limits(file, format, &input).await?;
        let mut target = output.as_os_str().to_owned();
        target.push("[Q=82,strip]");
        let args: Vec<OsString> = vec![
            input.path().as_os_str().to_owned(),
            "--size".into(),
            // ">" = only shrink; never upscale small originals.
            format!("{max_edge}x{max_edge}>").into(),
            // `strip` drops the colour profile, so the colours are converted
            // first: photos of phones are often Display P3, and libvips
            // decodes RAW to linear Rec. 2020 (ADR 0076).
            "--export-profile=srgb".into(),
            "-o".into(),
            target,
        ];
        let env = limits::vips_env(format);
        process::run_with_env(&self.tools.vipsthumbnail, &args, env, self.tools.timeout).await?;
        Ok(())
    }

    /// Decodes a photo with libvips (orientation applied once, converted to
    /// sRGB, alpha dropped) into a PPM, applies the recipe in-process and
    /// encodes the result as JPEG with libvips.
    async fn render_edited(
        &self,
        file: &Path,
        format: MediaFormat,
        recipe: &imgstow_domain::EditRecipe,
        max_edge: Option<u32>,
        output: &Path,
        export: Option<&PhotoEncoding>,
    ) -> AppResult<()> {
        if format.kind() == MediaKind::Video {
            return Err(AppError::Unsupported("videos are edited in a later version".into()));
        }
        if let Some(edge) = max_edge
            && !EDGE_RANGE.contains(&edge)
        {
            return Err(AppError::InvalidInput(format!("preview size {edge} is out of range")));
        }
        let input = VipsPath::new(file)?;
        self.check_image_limits(file, format, &input).await?;
        let parent = output
            .parent()
            .ok_or_else(|| AppError::internal("invalid output path"))?;
        let decoded = TempFile(parent.join(format!(".{}.in.ppm", imgstow_domain::JobId::new())));
        let edited = TempFile(parent.join(format!(".{}.out.ppm", imgstow_domain::JobId::new())));

        let edge = max_edge.unwrap_or(100_000);
        let mut target = decoded.0.as_os_str().to_owned();
        target.push("[strip]");
        let args: Vec<OsString> = vec![
            input.path().as_os_str().to_owned(),
            "--size".into(),
            format!("{edge}x{edge}>").into(),
            // `--export-profile` is understood by libvips 8.15 (Ubuntu 24.04) and 8.19.
            "--export-profile=srgb".into(),
            "-o".into(),
            target,
        ];
        process::run_with_env(
            &self.tools.vipsthumbnail,
            &args,
            limits::vips_env(format),
            self.tools.timeout,
        )
        .await?;

        let recipe = recipe.clone();
        let encoding = export.copied();
        let source = decoded.0.clone();
        let target = edited.0.clone();
        let max_pixels = if max_edge.is_some() {
            u64::from(edge) * u64::from(edge)
        } else {
            EDIT_MAX_PIXELS
        };
        tokio::task::spawn_blocking(move || -> AppResult<()> {
            let bytes = std::fs::read(&source).map_err(AppError::internal)?;
            let image = ppm::Image::from_ppm(&bytes, max_pixels)
                .map_err(|reason| AppError::Unsupported(format!("the picture cannot be edited: {reason}")))?;
            drop(bytes);
            let mut result = edit::apply(image, &recipe);
            let sixteen_bit = encoding.is_some_and(|e| e.sixteen_bit);
            if let Some(edge) = encoding.and_then(|e| e.max_edge) {
                result = edit::shrink_to(result, edge as usize);
            }
            let bytes = if sixteen_bit {
                result.to_ppm16()
            } else {
                result.to_ppm8()
            };
            std::fs::write(&target, bytes).map_err(AppError::internal)
        })
        .await
        .map_err(AppError::internal)??;

        let mut encoded = output.as_os_str().to_owned();
        encoded.push(save_options(export));
        let args: Vec<OsString> = vec!["copy".into(), edited.0.as_os_str().to_owned(), encoded];
        process::run(&self.tools.vips, &args, self.tools.timeout).await?;
        match tokio::fs::metadata(output).await {
            Ok(meta) if meta.len() > 0 => Ok(()),
            _ => Err(AppError::Unsupported(
                "no edited image could be produced from this file".into(),
            )),
        }
    }

    /// A poster frame: chosen by FFmpeg's `thumbnail` filter among the first
    /// frames (from the trim start of an edited video), display rotation
    /// applied by FFmpeg, then the recipe's turns and flips.
    async fn render_video(
        &self,
        file: &Path,
        max_edge: u32,
        output: &Path,
        recipe: Option<&imgstow_domain::EditRecipe>,
    ) -> AppResult<()> {
        let args = poster_args(file, max_edge, output, recipe);
        process::run(&self.tools.ffmpeg, &args, self.tools.timeout).await?;
        Ok(())
    }
}

/// FFmpeg arguments of a poster frame (see [`MediaRenderer::render_video`]).
fn poster_args(
    file: &Path,
    max_edge: u32,
    output: &Path,
    recipe: Option<&imgstow_domain::EditRecipe>,
) -> Vec<OsString> {
    let mut filters = vec!["thumbnail=n=60".to_owned()];
    if let Some(recipe) = recipe {
        filters.extend(video_geometry_filters(&recipe.geometry).iter().map(|f| (*f).to_owned()));
    }
    filters.push(format!(
        "scale=w=min({max_edge}\\,iw):h=min({max_edge}\\,ih):force_original_aspect_ratio=decrease"
    ));
    let filter = filters.join(",");
    let max_pixels = limits::MAX_VIDEO_PIXELS.to_string();
    let start = recipe.map_or(0, |r| r.video.trim_start_ms);
    let seek = format!("{}.{:03}", start / 1000, start % 1000);
    let args: Vec<OsString> = [
        "-nostdin",
        "-v",
        "error",
        "-threads",
        "2",
        "-max_pixels",
        &max_pixels,
        "-ss",
        &seek,
    ]
    .into_iter()
    .map(OsString::from)
    .chain(limits::ffmpeg_input(file))
    .chain(
        [
            "-map",
            "0:v:0",
            "-an",
            "-sn",
            "-dn",
            "-vf",
            &filter,
            "-frames:v",
            "1",
            "-update",
            "1",
            "-c:v",
            "mjpeg",
            "-q:v",
            "3",
            "-f",
            "image2",
            "-y",
        ]
        .into_iter()
        .map(OsString::from),
    )
    .chain([output.as_os_str().to_owned()])
    .collect();
    args
}

/// FFmpeg filters for a recipe's turns (clockwise) and then flips, the order
/// the photo pipeline uses (ADR 0033); applied after the display rotation.
pub fn video_geometry_filters(g: &imgstow_domain::edit::Geometry) -> Vec<&'static str> {
    let mut out = Vec::new();
    match g.quarter_turns % 4 {
        1 => out.push("transpose=clock"),
        2 => out.extend(["hflip", "vflip"]),
        3 => out.push("transpose=cclock"),
        _ => {}
    }
    if g.flip_horizontal {
        out.push("hflip");
    }
    if g.flip_vertical {
        out.push("vflip");
    }
    out
}

/// Largest converted preview file; FFmpeg stops writing beyond it.
const VIDEO_PREVIEW_MAX_BYTES: u64 = 4 << 30;
/// Encoder threads of one conversion.
const VIDEO_THREADS: &str = "2";

impl MediaRenderer {
    /// FFmpeg arguments of a converted preview: the first video stream scaled
    /// to at most `max_edge` (even sizes, rotation applied by FFmpeg), the
    /// first audio stream when wanted, VP9 (realtime speed, constant quality)
    /// and Opus in WebM. Progress goes to stdout.
    fn preview_args(file: &Path, request: &VideoPreviewRequest, output: &Path) -> Vec<OsString> {
        let edge = request.max_edge;
        let filter = format!(
            "scale=w=min({edge}\\,iw):h=min({edge}\\,ih):force_original_aspect_ratio=decrease:force_divisible_by=2,format=yuv420p"
        );
        let max_pixels = limits::MAX_VIDEO_PIXELS.to_string();
        let max_bytes = VIDEO_PREVIEW_MAX_BYTES.to_string();
        let mut args: Vec<OsString> = [
            "-nostdin",
            "-v",
            "error",
            "-nostats",
            "-progress",
            "pipe:1",
            "-threads",
            VIDEO_THREADS,
            "-max_pixels",
            &max_pixels,
        ]
        .into_iter()
        .map(OsString::from)
        .collect();
        args.extend(limits::ffmpeg_input(file));
        let mut rest: Vec<&str> = vec!["-map", "0:v:0", "-sn", "-dn", "-map_metadata", "-1", "-vf", &filter];
        rest.extend([
            "-c:v",
            "libvpx-vp9",
            "-deadline",
            "realtime",
            "-cpu-used",
            "8",
            "-row-mt",
            "1",
            "-crf",
            "36",
            "-b:v",
            "0",
            "-threads",
            VIDEO_THREADS,
        ]);
        if request.audio {
            rest.extend(["-map", "0:a:0?", "-c:a", "libopus", "-b:a", "96k", "-ac", "2"]);
        } else {
            rest.push("-an");
        }
        rest.extend(["-fs", &max_bytes, "-f", "webm", "-y"]);
        args.extend(rest.into_iter().map(OsString::from));
        args.push(output.as_os_str().to_owned());
        args
    }

    /// Checks a converted preview with ffprobe: a VP9 stream with a size, and
    /// the duration of the original within half a second or 2 %.
    async fn check_preview(&self, output: &Path, request: &VideoPreviewRequest) -> AppResult<()> {
        let bad = |what: &str| AppError::Unsupported(format!("the converted video is not valid: {what}"));
        let out = self.probe_output(output).await?.map_err(|e| bad(&e))?;
        let probe = probe::parse_ffprobe(&String::from_utf8_lossy(&out.stdout)).map_err(|e| bad(&e))?;
        if probe.video_codec.as_deref() != Some("vp9") {
            return Err(bad("no VP9 stream"));
        }
        let edge = probe.width.zip(probe.height).map(|(w, h)| w.max(h));
        if !edge.is_some_and(|e| e <= request.max_edge) {
            return Err(bad("unexpected size"));
        }
        if let (Some(expected), Some(actual)) = (request.duration_ms, probe.duration_ms) {
            let tolerance = 500.max(expected / 50);
            if expected.abs_diff(actual) > tolerance {
                return Err(bad(&format!("{actual} ms instead of {expected} ms")));
            }
        }
        Ok(())
    }
}

impl MediaRenderer {
    /// ffprobe's report on a video, an original or a converted one. A
    /// file ffprobe cannot read is the inner error, so the caller can name it
    /// as an invalid result; a missing tool or a timeout stays the outer one.
    async fn probe_output(&self, output: &Path) -> AppResult<Result<process::ToolOutput, String>> {
        let args: Vec<OsString> = ["-v", "error", "-print_format", "json", "-show_format", "-show_streams"]
            .into_iter()
            .map(OsString::from)
            .chain(limits::ffmpeg_input(output))
            .collect();
        match process::run(&self.tools.ffprobe, &args, self.tools.timeout).await {
            Ok(out) => Ok(Ok(out)),
            Err(AppError::Unsupported(reason)) => Ok(Err(reason)),
            Err(other) => Err(other),
        }
    }
}

/// FFmpeg's name of the H.264 encoder of macOS.
const VIDEOTOOLBOX: &str = "h264_videotoolbox";

/// Bits per second for VideoToolbox. They grow slower than the pixels per
/// second, because larger pictures need fewer bits per pixel: about 12.6, 6.3
/// and 3.1 Mbit/s for 1080p at 30 frames per second, 2.1, 1.1 and 0.5 for
/// 640 × 360 at 25. What the probe does not know counts as 1080p at 30.
fn videotoolbox_bit_rate(job: &VideoJob, source: &probe::VideoProbe) -> u64 {
    let (width, height) = source.width.zip(source.height).unwrap_or((1920, 1080));
    let (width, height) = (f64::from(width), f64::from(height));
    let edge = f64::from(job.encoding.max_edge.unwrap_or(KEEP_SIZE_EDGE));
    let shrink = (edge / width.max(height)).min(1.0);
    let frames = source.frame_rate.unwrap_or(30.0).clamp(1.0, 240.0);
    let factor = match job.encoding.quality {
        VideoQuality::High => 18.0,
        VideoQuality::Medium => 9.0,
        VideoQuality::Small => 4.5,
    };
    let rate = factor * (width * height * shrink * shrink * frames).powf(0.75);
    rate.clamp(200_000.0, 150_000_000.0) as u64
}

/// Largest longer edge when an export keeps the size (only rounds to even
/// sizes, which the encoders need).
const KEEP_SIZE_EDGE: u32 = 16_384;

impl MediaRenderer {
    /// FFmpeg arguments of an exported video: the clip (accurate seek and
    /// duration), the recipe's turns and flips after the display rotation,
    /// shrunk to the size asked for (never enlarged, even sizes), 8-bit 4:2:0,
    /// the chosen codecs at a constant quality, the first sound track unless
    /// it is left out, no metadata of the original. `source` is the probe of
    /// the original, for an encoder that needs a bit rate.
    fn export_args(
        file: &Path,
        job: &VideoJob,
        video_encoder: &str,
        source: &probe::VideoProbe,
        output: &Path,
        threads: usize,
    ) -> Vec<OsString> {
        let v = &job.recipe.video;
        let edge = job.encoding.max_edge.unwrap_or(KEEP_SIZE_EDGE);
        let mut filters: Vec<String> = video_geometry_filters(&job.recipe.geometry)
            .into_iter()
            .map(str::to_owned)
            .collect();
        filters.push(format!(
            "scale=w=min({edge}\\,iw):h=min({edge}\\,ih):force_original_aspect_ratio=decrease:force_divisible_by=2"
        ));
        filters.push("format=yuv420p".into());
        let filter = filters.join(",");
        let threads = threads.to_string();
        let max_pixels = limits::MAX_VIDEO_PIXELS.to_string();
        let seconds = |ms: u64| format!("{}.{:03}", ms / 1000, ms % 1000);
        let mut args: Vec<OsString> = Vec::new();
        let mut push = |items: &[&str]| args.extend(items.iter().map(OsString::from));
        push(&[
            "-nostdin",
            "-v",
            "error",
            "-nostats",
            "-progress",
            "pipe:1",
            "-threads",
            &threads,
        ]);
        push(&["-max_pixels", &max_pixels]);
        if v.trim_start_ms > 0 {
            push(&["-ss", &seconds(v.trim_start_ms)]);
        }
        args.extend(limits::ffmpeg_input(file));
        let mut push = |items: &[&str]| args.extend(items.iter().map(OsString::from));
        if let Some(end) = v.trim_end_ms {
            push(&["-t", &seconds(end.saturating_sub(v.trim_start_ms))]);
        }
        push(&["-map", "0:v:0", "-sn", "-dn", "-map_metadata", "-1", "-vf", &filter]);
        let (crf, bitrate) = match (job.encoding.format, job.encoding.quality) {
            (VideoFormat::Mp4H264, VideoQuality::High) => ("18", "192k"),
            (VideoFormat::Mp4H264, VideoQuality::Medium) => ("23", "160k"),
            (VideoFormat::Mp4H264, VideoQuality::Small) => ("28", "128k"),
            (VideoFormat::WebmVp9, VideoQuality::High) => ("24", "160k"),
            (VideoFormat::WebmVp9, VideoQuality::Medium) => ("32", "128k"),
            (VideoFormat::WebmVp9, VideoQuality::Small) => ("40", "96k"),
            (VideoFormat::WebmAv1, VideoQuality::High) => ("26", "160k"),
            (VideoFormat::WebmAv1, VideoQuality::Medium) => ("34", "128k"),
            (VideoFormat::WebmAv1, VideoQuality::Small) => ("42", "96k"),
        };
        let audio_encoder = job.encoding.format.audio_encoder();
        push(&["-c:v", video_encoder]);
        if video_encoder == "h264_mf" {
            // Media Foundation has no CRF but a quality from 0 to 100, higher
            // is better (ADR 0072). Its software encoder gives the same
            // result on every machine.
            let quality = match job.encoding.quality {
                VideoQuality::High => "85",
                VideoQuality::Medium => "70",
                VideoQuality::Small => "50",
            };
            push(&["-rate_control", "quality", "-quality", quality, "-hw_encoding", "0"]);
        } else if video_encoder == VIDEOTOOLBOX {
            // VideoToolbox has a constant quality on Apple silicon only, so
            // every Mac gets a bit rate for the size and the frame rate
            // (ADR 0072). Where no hardware encoder is free, macOS encodes in
            // software. FFmpeg's default key frame distance is 12 frames.
            let rate = videotoolbox_bit_rate(job, source).to_string();
            push(&["-b:v", &rate, "-allow_sw", "1", "-g", "250", "-profile:v", "high"]);
        } else {
            push(&["-crf", crf]);
        }
        match job.encoding.format {
            VideoFormat::Mp4H264 => {
                if video_encoder == "libx264" {
                    push(&["-preset", "medium", "-profile:v", "high"]);
                }
                push(&["-movflags", "+faststart"]);
            }
            VideoFormat::WebmVp9 => push(&["-b:v", "0", "-deadline", "good", "-cpu-used", "4", "-row-mt", "1"]),
            VideoFormat::WebmAv1 => push(&["-preset", "8"]),
        }
        if job.with_audio() {
            push(&["-map", "0:a:0?", "-c:a", audio_encoder, "-b:a", bitrate, "-ac", "2"]);
        } else {
            push(&["-an"]);
        }
        let container = match job.encoding.format {
            VideoFormat::Mp4H264 => "mp4",
            VideoFormat::WebmVp9 | VideoFormat::WebmAv1 => "webm",
        };
        push(&["-f", container, "-y"]);
        args.push(output.as_os_str().to_owned());
        args
    }

    /// Checks an exported video with ffprobe: the chosen codecs, a sound
    /// track exactly when wanted, at most the size asked for, and the clip's
    /// length within 0.3 s or 3 %.
    async fn check_export(&self, output: &Path, job: &VideoJob) -> AppResult<()> {
        let bad = |what: String| AppError::Unsupported(format!("the exported video is not valid: {what}"));
        let out = self.probe_output(output).await?.map_err(bad)?;
        let probe = probe::parse_ffprobe(&String::from_utf8_lossy(&out.stdout)).map_err(bad)?;
        let (video, audio) = job.encoding.format.codecs();
        if probe.video_codec.as_deref() != Some(video) {
            return Err(bad(format!("{:?} instead of {video}", probe.video_codec)));
        }
        let wanted_audio = job.with_audio().then_some(audio);
        if probe.audio_codec.as_deref() != wanted_audio {
            return Err(bad(format!(
                "sound {:?} instead of {wanted_audio:?}",
                probe.audio_codec
            )));
        }
        let limit = job.encoding.max_edge.unwrap_or(KEEP_SIZE_EDGE);
        if !probe.width.zip(probe.height).is_some_and(|(w, h)| w.max(h) <= limit) {
            return Err(bad("unexpected size".into()));
        }
        if let (Some(expected), Some(actual)) = (job.clip_ms(), probe.duration_ms) {
            let tolerance = 300.max(expected * 3 / 100);
            if expected.abs_diff(actual) > tolerance {
                return Err(bad(format!("{actual} ms instead of {expected} ms")));
            }
        }
        Ok(())
    }
}

#[async_trait]
impl ThumbnailRenderer for MediaRenderer {
    fn generator(&self) -> String {
        self.generator.clone()
    }

    async fn render(&self, file: &Path, format: MediaFormat, max_edge: u32, output: &Path) -> AppResult<()> {
        if !EDGE_RANGE.contains(&max_edge) {
            return Err(AppError::InvalidInput(format!(
                "thumbnail size {max_edge} is out of range"
            )));
        }
        match format.kind() {
            MediaKind::Image | MediaKind::Raw => self.render_image(file, format, max_edge, output).await?,
            MediaKind::Video => self.render_video(file, max_edge, output, None).await?,
        }
        // A tool that exits successfully without producing output is a content failure.
        match tokio::fs::metadata(output).await {
            Ok(meta) if meta.len() > 0 => Ok(()),
            _ => Err(AppError::Unsupported(
                "no preview image could be produced from this file".into(),
            )),
        }
    }

    async fn render_edit(
        &self,
        file: &Path,
        format: MediaFormat,
        recipe: &imgstow_domain::EditRecipe,
        max_edge: Option<u32>,
        output: &Path,
    ) -> AppResult<()> {
        self.render_edited(file, format, recipe, max_edge, output, None).await
    }

    async fn render_edited_derivative(
        &self,
        file: &Path,
        format: MediaFormat,
        recipe: &imgstow_domain::EditRecipe,
        max_edge: u32,
        output: &Path,
    ) -> AppResult<()> {
        if !EDGE_RANGE.contains(&max_edge) {
            return Err(AppError::InvalidInput(format!("size {max_edge} is out of range")));
        }
        if format.kind() == MediaKind::Video {
            self.render_video(file, max_edge, output, Some(recipe)).await?;
            return match tokio::fs::metadata(output).await {
                Ok(meta) if meta.len() > 0 => Ok(()),
                _ => Err(AppError::Unsupported(
                    "no poster frame could be produced from this video".into(),
                )),
            };
        }
        let encoding = PhotoEncoding {
            format: PhotoFormat::Jpeg,
            quality: DERIVATIVE_QUALITY,
            max_edge: Some(max_edge),
            sixteen_bit: false,
        };
        let decode = decode_edge(recipe, max_edge);
        self.render_edited(file, format, recipe, Some(decode), output, Some(&encoding))
            .await
    }

    async fn export_edit(
        &self,
        file: &Path,
        format: MediaFormat,
        recipe: &imgstow_domain::EditRecipe,
        encoding: &PhotoEncoding,
        output: &Path,
    ) -> AppResult<()> {
        self.render_edited(file, format, recipe, None, output, Some(encoding))
            .await
    }

    async fn perceptual_hash(&self, file: &Path, format: MediaFormat, scratch: &Path) -> AppResult<u64> {
        if format.kind() == MediaKind::Video {
            return Err(AppError::Unsupported("videos are not compared".into()));
        }
        let input = VipsPath::new(file)?;
        self.check_image_limits(file, format, &input).await?;
        tokio::fs::create_dir_all(scratch).await.map_err(AppError::internal)?;
        let decoded = TempFile(scratch.join(format!(".{}.hash.ppm", imgstow_domain::JobId::new())));
        let mut target = decoded.0.as_os_str().to_owned();
        target.push("[strip]");
        // Shrink-on-load and area averaging down to exactly 9×8, upright, sRGB.
        let args: Vec<OsString> = vec![
            input.path().as_os_str().to_owned(),
            "--size".into(),
            "9x8!".into(),
            "--export-profile=srgb".into(),
            "-o".into(),
            target,
        ];
        process::run_with_env(
            &self.tools.vipsthumbnail,
            &args,
            limits::vips_env(format),
            self.tools.timeout,
        )
        .await?;
        let bytes = tokio::fs::read(&decoded.0).await.map_err(AppError::internal)?;
        let image = ppm::Image::from_ppm(&bytes, 72)
            .map_err(|reason| AppError::Unsupported(format!("the picture cannot be compared: {reason}")))?;
        dhash(&image).ok_or_else(|| AppError::Unsupported("the picture cannot be compared".into()))
    }

    async fn convert_video_preview(
        &self,
        file: &Path,
        request: &VideoPreviewRequest,
        output: &Path,
        progress: &(dyn Fn(f32) + Send + Sync),
        cancel: &CancellationToken,
    ) -> AppResult<()> {
        let args = Self::preview_args(file, request, output);
        let limit = self.capped(conversion_time_limit(request.duration_ms));
        process::run_cancellable(&self.tools.ffmpeg, &args, limit, cancel, |line| {
            if let Some(p) = progress_from_line(line, request.duration_ms) {
                progress(p);
            }
        })
        .await?;
        self.check_preview(output, request).await
    }

    async fn export_video(
        &self,
        file: &Path,
        job: &VideoJob,
        output: &Path,
        progress: &(dyn Fn(f32) + Send + Sync),
        cancel: &CancellationToken,
    ) -> AppResult<()> {
        let threads = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(2, 8));
        // The request was checked against the encoders FFmpeg has; when they
        // are unknown, FFmpeg itself says what it lacks.
        let format = job.encoding.format;
        let encoder = self
            .encoders
            .as_ref()
            .and_then(|set| format.choose_video_encoder(set))
            .unwrap_or(format.video_encoders()[0]);
        let source = if encoder == VIDEOTOOLBOX {
            let out = self.probe_output(file).await?.map_err(AppError::Unsupported)?;
            probe::parse_ffprobe(&String::from_utf8_lossy(&out.stdout)).map_err(AppError::Unsupported)?
        } else {
            probe::VideoProbe::default()
        };
        let args = Self::export_args(file, job, encoder, &source, output, threads);
        let clip = job.clip_ms();
        let limit = self.capped(export_time_limit(clip));
        process::run_cancellable(&self.tools.ffmpeg, &args, limit, cancel, |line| {
            if let Some(p) = progress_from_line(line, clip) {
                progress(p);
            }
        })
        .await?;
        self.check_export(output, job).await
    }

    fn video_encoders(&self) -> Option<std::collections::BTreeSet<String>> {
        self.encoders.clone()
    }

    fn video_decoders(&self) -> Option<std::collections::BTreeSet<String>> {
        self.decoders.clone()
    }

    async fn tools(&self) -> Vec<ToolStatus> {
        let mut out = Vec::new();
        for (name, path, args) in [
            ("vipsthumbnail", &self.tools.vipsthumbnail, &["--version"][..]),
            ("ffmpeg", &self.tools.ffmpeg, &["-version"][..]),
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
}

/// JPEG quality of edited thumbnails and previews.
const DERIVATIVE_QUALITY: u8 = 85;

/// Longer edge to decode at so that the cropped and straightened picture
/// still has `max_edge` pixels on its longer side (within [`EDGE_RANGE`]).
fn decode_edge(recipe: &imgstow_domain::EditRecipe, max_edge: u32) -> u32 {
    let g = &recipe.geometry;
    let crop = g.crop.map_or(1.0, |c| c.width.min(c.height)).max(0.05);
    // Straightening keeps the largest upright rectangle; cos + 2 sin bounds
    // the loss for aspect ratios up to 2:1.
    let angle = g.straighten.abs().to_radians();
    let straighten = angle.cos() + 2.0 * angle.sin();
    let wanted = (max_edge as f32 * straighten / crop).ceil() as u32;
    wanted.clamp(max_edge, *EDGE_RANGE.end())
}

/// libvips save options: an edit preview is a plain JPEG; an export embeds
/// the sRGB profile and nothing else (`strip` drops every other piece of
/// metadata, the PPM carries none anyway).
fn save_options(export: Option<&PhotoEncoding>) -> String {
    let Some(e) = export else {
        return format!("[Q={EDIT_PREVIEW_QUALITY},strip]");
    };
    match e.format {
        PhotoFormat::Jpeg => format!("[Q={},optimize_coding,strip,profile=srgb]", e.quality),
        PhotoFormat::Webp => format!("[Q={},strip,profile=srgb]", e.quality),
        PhotoFormat::Png => "[compression=6,strip,profile=srgb]".into(),
        PhotoFormat::Tiff => "[compression=lzw,predictor=horizontal,strip,profile=srgb]".into(),
    }
}

/// Removes a temporary file when dropped (also on errors and cancellation).
/// dHash of a 9×8 picture: per row, 8 bits for "brighter than the right
/// neighbour", rows from top to bottom, the first row in the lowest byte.
pub fn dhash(image: &ppm::Image) -> Option<u64> {
    if image.width != 9 || image.height != 8 {
        return None;
    }
    let grey = |x: usize, y: usize| {
        let [r, g, b] = image.pixel(x, y);
        0.299 * r + 0.587 * g + 0.114 * b
    };
    let mut hash = 0u64;
    for y in 0..8 {
        for x in 0..8 {
            if grey(x, y) > grey(x + 1, y) {
                hash |= 1 << (8 * y + x);
            }
        }
    }
    Some(hash)
}

struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use imgstow_domain::EditRecipe;

    /// VID-01.3: every FFmpeg run over an original reads it as a plain local
    /// file of an allowed container, decodes frames up to the pixel limit
    /// with a bounded number of threads, reads nothing from stdin and writes
    /// only the output named last.
    #[test]
    fn every_ffmpeg_run_is_limited() {
        let file = Path::new("/media/-i odd:name.mp4");
        let out = Path::new("/cache/out.tmp");
        let job = VideoJob {
            encoding: imgstow_application::video_export::VideoEncoding {
                format: VideoFormat::Mp4H264,
                quality: VideoQuality::Medium,
                max_edge: None,
                keep_audio: true,
            },
            recipe: EditRecipe::default(),
            source_duration_ms: Some(1000),
            source_has_audio: true,
        };
        let preview = VideoPreviewRequest {
            max_edge: 1280,
            duration_ms: Some(1000),
            audio: true,
        };
        let unknown = probe::VideoProbe::default();
        let export = |encoder| MediaRenderer::export_args(file, &job, encoder, &unknown, out, 64);
        let runs = [
            ("poster", poster_args(file, 320, out, None)),
            ("preview", MediaRenderer::preview_args(file, &preview, out)),
            ("export", export("libx264")),
            ("export with Media Foundation", export("h264_mf")),
            ("export with VideoToolbox", export(VIDEOTOOLBOX)),
        ];
        for (name, args) in runs {
            let args: Vec<String> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
            let value = |key: &str| {
                let at = args
                    .iter()
                    .position(|a| a == key)
                    .unwrap_or_else(|| panic!("{name}: no {key}"));
                args[at + 1].clone()
            };
            assert_eq!(args[0], "-nostdin", "{name}");
            assert_eq!(value("-protocol_whitelist"), "file", "{name}");
            assert_eq!(value("-format_whitelist"), limits::VIDEO_DEMUXERS, "{name}");
            assert_eq!(value("-i"), "file:/media/-i odd:name.mp4", "{name}");
            assert_eq!(value("-max_pixels"), limits::MAX_VIDEO_PIXELS.to_string(), "{name}");
            assert!(value("-threads").parse::<usize>().is_ok(), "{name}");
            assert_eq!(args.iter().filter(|a| *a == "-i").count(), 1, "{name}: one input");
            assert_eq!(args.last().map(String::as_str), Some("/cache/out.tmp"), "{name}");
            // The input options come before the input they apply to.
            let input = args.iter().position(|a| a == "-i").unwrap();
            for key in ["-protocol_whitelist", "-format_whitelist", "-max_pixels"] {
                assert!(args.iter().position(|a| a == key).unwrap() < input, "{name}: {key}");
            }
        }
        // Previews have a size limit; exports a thread count the caller bounds.
        let preview = MediaRenderer::preview_args(file, &preview, out);
        assert!(preview.iter().any(|a| a == "-fs"));
    }

    #[test]
    fn videotoolbox_gets_a_bit_rate_for_the_exported_size() {
        let rate = |quality, max_edge, source: &probe::VideoProbe| {
            let job = VideoJob {
                encoding: imgstow_application::video_export::VideoEncoding {
                    format: VideoFormat::Mp4H264,
                    quality,
                    max_edge,
                    keep_audio: true,
                },
                recipe: EditRecipe::default(),
                source_duration_ms: None,
                source_has_audio: false,
            };
            videotoolbox_bit_rate(&job, source)
        };
        let source = |width, height, fps| probe::VideoProbe {
            width: Some(width),
            height: Some(height),
            frame_rate: Some(fps),
            ..Default::default()
        };
        let (high, medium, small) = (VideoQuality::High, VideoQuality::Medium, VideoQuality::Small);
        let hd = source(1920, 1080, 30.0);
        assert!((12_000_000..13_000_000).contains(&rate(high, None, &hd)));
        assert!((6_000_000..6_500_000).contains(&rate(medium, None, &hd)));
        assert!((3_000_000..3_300_000).contains(&rate(small, None, &hd)));
        assert_eq!(rate(high, None, &probe::VideoProbe::default()), rate(high, None, &hd));
        // Shrunk to the size asked for, portrait or landscape, never enlarged.
        let uhd = source(2160, 3840, 30.0);
        assert!(rate(high, Some(1920), &uhd).abs_diff(rate(high, None, &hd)) < 10);
        assert_eq!(rate(high, Some(4096), &hd), rate(high, None, &hd));
        assert_eq!(rate(small, None, &source(16, 16, 1.0)), 200_000);
        assert_eq!(rate(high, None, &source(16_384, 16_384, 240.0)), 150_000_000);
    }

    #[tokio::test]
    async fn media_foundation_makes_mp4_without_x264() {
        system_encoder_makes_mp4("h264_mf", "IMGSTOW_REQUIRE_MEDIA_FOUNDATION").await;
    }

    #[tokio::test]
    async fn videotoolbox_makes_mp4_without_x264() {
        system_encoder_makes_mp4(VIDEOTOOLBOX, "IMGSTOW_REQUIRE_VIDEOTOOLBOX").await;
    }

    /// ADR 0072: without x264, MP4 is made with the encoder of the system.
    /// Runs where FFmpeg has it; the variable `required` (set in CI on that
    /// system) makes its absence a failure.
    async fn system_encoder_makes_mp4(encoder: &str, required: &str) {
        let mut renderer = MediaRenderer::detect(RenderTools::discover(None)).await;
        if !renderer.encoders.as_ref().is_some_and(|e| e.contains(encoder)) {
            assert!(std::env::var_os(required).is_none(), "FFmpeg has no {encoder}");
            eprintln!("skipped: FFmpeg has no {encoder}");
            return;
        }
        renderer.encoders.as_mut().unwrap().remove("libx264");
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.mkv");
        let made = std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=640x360:rate=25:duration=2",
            ])
            .args(["-f", "lavfi", "-i", "sine=duration=2", "-c:v", "ffv1", "-c:a", "flac"])
            .arg(&source)
            .status()
            .unwrap();
        assert!(made.success());
        let mut sizes = Vec::new();
        for quality in [VideoQuality::High, VideoQuality::Medium, VideoQuality::Small] {
            let job = VideoJob {
                encoding: imgstow_application::video_export::VideoEncoding {
                    format: VideoFormat::Mp4H264,
                    quality,
                    max_edge: None,
                    keep_audio: true,
                },
                recipe: EditRecipe::default(),
                source_duration_ms: Some(2000),
                source_has_audio: true,
            };
            let out = dir.path().join(format!("{quality:?}.mp4"));
            // Also checks codecs, sound and length with ffprobe.
            renderer
                .export_video(&source, &job, &out, &|_| {}, &CancellationToken::new())
                .await
                .unwrap_or_else(|e| panic!("{quality:?}: {e}"));
            sizes.push(std::fs::metadata(&out).unwrap().len());
        }
        println!("sizes high, medium, small: {sizes:?}");
        assert!(sizes[0] > sizes[1] && sizes[1] > sizes[2], "{sizes:?}");
    }

    use imgstow_domain::edit::CropRect;

    #[test]
    fn crops_and_straightening_decode_larger_within_limits() {
        let mut recipe = EditRecipe::default();
        assert_eq!(decode_edge(&recipe, 320), 320);
        recipe.geometry.crop = Some(CropRect {
            x: 0.25,
            y: 0.0,
            width: 0.5,
            height: 1.0,
        });
        assert_eq!(decode_edge(&recipe, 320), 640);
        recipe.geometry.straighten = 10.0;
        assert!(decode_edge(&recipe, 320) > 640);
        assert_eq!(decode_edge(&recipe, 2048), *EDGE_RANGE.end(), "capped");
    }
}

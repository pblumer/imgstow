//! Video playback decisions (MED-01.3, VID-01.1; ADR 0042).
//!
//! The container (file format) and the codecs are separate questions. A video
//! is played from its original only when browsers commonly play that
//! combination; every other video gets a converted preview. A codec for which
//! the installed FFmpeg has no decoder is reported instead of failing silently.

use imgstow_domain::MediaFormat;
use serde::Serialize;
use std::collections::BTreeSet;
use utoipa::ToSchema;

/// How the viewer plays a video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum VideoPlayback {
    /// Browsers commonly play the original; it is streamed as it is. A
    /// browser that still fails falls back to the converted preview.
    Original,
    /// The original needs a converted preview (WebM with VP9 and Opus).
    Converted,
    /// The installed FFmpeg cannot decode the video, or the file could not be
    /// read as a video; only the poster or a placeholder is shown.
    Unavailable,
}

/// Playback facts of a video for the details and the viewer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct VideoInfo {
    pub playback: VideoPlayback,
    /// Codecs of this video that the installed FFmpeg cannot decode (video
    /// first). Empty when every codec is decodable or the decoders are unknown.
    pub missing_decoders: Vec<String>,
}

/// Video codecs browsers commonly decode, per container.
fn browser_video(format: MediaFormat, codec: &str) -> bool {
    match format {
        MediaFormat::Mp4 | MediaFormat::Mov => matches!(codec, "h264" | "av1" | "vp9"),
        MediaFormat::Webm => matches!(codec, "vp8" | "vp9" | "av1"),
        _ => false,
    }
}

/// Audio codecs browsers commonly decode, per container.
fn browser_audio(format: MediaFormat, codec: &str) -> bool {
    match format {
        MediaFormat::Mp4 | MediaFormat::Mov => matches!(codec, "aac" | "mp3" | "opus" | "flac"),
        MediaFormat::Webm => matches!(codec, "opus" | "vorbis"),
        _ => false,
    }
}

/// Decides how a video is played. `decoders` are the codec names the installed
/// FFmpeg decodes in software, `None` when unknown (no codec is then reported
/// missing).
pub fn video_info(
    format: MediaFormat,
    video_codec: Option<&str>,
    audio_codec: Option<&str>,
    decoders: Option<&BTreeSet<String>>,
) -> VideoInfo {
    let missing: Vec<String> = match decoders {
        Some(set) => [video_codec, audio_codec]
            .into_iter()
            .flatten()
            .filter(|c| !set.contains(*c))
            .map(str::to_owned)
            .collect(),
        None => Vec::new(),
    };
    let video_missing = video_codec.is_some_and(|c| missing.iter().any(|m| m == c));
    let playback = if video_missing || video_codec.is_none() {
        VideoPlayback::Unavailable
    } else if video_codec.is_some_and(|v| browser_video(format, v))
        && audio_codec.is_none_or(|a| browser_audio(format, a))
    {
        VideoPlayback::Original
    } else {
        VideoPlayback::Converted
    };
    VideoInfo {
        playback,
        missing_decoders: missing,
    }
}

/// MIME type under which an original that browsers play is served. MOV files
/// with these codecs are served as MP4, which they are compatible with and
/// which every browser accepts.
pub fn original_content_type(format: MediaFormat) -> Option<&'static str> {
    match format {
        MediaFormat::Mp4 | MediaFormat::Mov => Some("video/mp4"),
        MediaFormat::Webm => Some("video/webm"),
        _ => None,
    }
}

/// Longer edge of converted previews in pixels (720p for 16:9); videos are
/// never enlarged.
pub const VIDEO_PREVIEW_EDGE: u32 = 1280;

/// What a converted preview is made from (ADR 0042).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoPreviewRequest {
    /// Longer edge of the preview; smaller videos keep their size.
    pub max_edge: u32,
    /// Duration of the original from the probe, for progress and the time
    /// limit.
    pub duration_ms: Option<u64>,
    /// Keep the first audio stream (false when it has no decoder).
    pub audio: bool,
}

/// Time limit of a conversion: generous for short clips, proportional for
/// long ones, never unbounded.
pub fn conversion_time_limit(duration_ms: Option<u64>) -> std::time::Duration {
    const MIN: u64 = 120;
    const MAX: u64 = 12 * 3600;
    let secs = duration_ms.map_or(MAX / 4, |ms| (ms / 1000).saturating_mul(8));
    std::time::Duration::from_secs(secs.clamp(MIN, MAX))
}

/// Progress of a conversion from FFmpeg's `-progress` output: the share of
/// `duration_ms` reached by `out_time_us`, `Some(1.0)` at `progress=end`.
pub fn progress_from_line(line: &str, duration_ms: Option<u64>) -> Option<f32> {
    let (key, value) = line.trim().split_once('=')?;
    match key {
        "progress" if value == "end" => Some(1.0),
        "out_time_us" | "out_time_ms" => {
            let reached: u64 = value.parse().ok()?;
            let total = duration_ms.filter(|d| *d > 0)? * 1000;
            Some((reached as f64 / total as f64).clamp(0.0, 0.99) as f32)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    #[test]
    fn container_and_codec_decide_together() {
        use MediaFormat::*;
        use VideoPlayback::*;
        let all = set(&["h264", "hevc", "vp9", "av1", "mjpeg", "aac", "opus", "pcm_s16le"]);
        let cases = [
            (Mp4, Some("h264"), Some("aac"), Original),
            (Mov, Some("h264"), Some("aac"), Original),
            (Mov, Some("hevc"), Some("aac"), Converted),
            (Webm, Some("vp9"), Some("opus"), Original),
            (Webm, Some("vp9"), None, Original),
            (Mkv, Some("h264"), Some("aac"), Converted),
            (Avi, Some("mjpeg"), Some("pcm_s16le"), Converted),
            (Mp4, Some("h264"), Some("pcm_s16le"), Converted),
            (Mp4, None, None, Unavailable),
        ];
        for (format, video, audio, expected) in cases {
            let info = video_info(format, video, audio, Some(&all));
            assert_eq!(info.playback, expected, "{format:?} {video:?} {audio:?}");
            assert!(info.missing_decoders.is_empty());
        }
    }

    #[test]
    fn missing_decoders_are_named() {
        let some = set(&["h264", "aac"]);
        let info = video_info(MediaFormat::Mkv, Some("hevc"), Some("aac"), Some(&some));
        assert_eq!(info.playback, VideoPlayback::Unavailable);
        assert_eq!(info.missing_decoders, vec!["hevc".to_owned()]);
        // A missing audio decoder still allows a (silent) converted preview.
        let info = video_info(MediaFormat::Mp4, Some("h264"), Some("ac3"), Some(&some));
        assert_eq!(info.playback, VideoPlayback::Converted);
        assert_eq!(info.missing_decoders, vec!["ac3".to_owned()]);
        // Unknown decoders: nothing is reported missing.
        let info = video_info(MediaFormat::Mkv, Some("hevc"), None, None);
        assert_eq!(info.playback, VideoPlayback::Converted);
        assert!(info.missing_decoders.is_empty());
    }

    #[test]
    fn progress_and_time_limits_follow_the_duration() {
        assert_eq!(progress_from_line("out_time_us=5000000", Some(10_000)), Some(0.5));
        assert_eq!(progress_from_line("out_time_us=99000000", Some(10_000)), Some(0.99));
        assert_eq!(progress_from_line("out_time_us=N/A", Some(10_000)), None);
        assert_eq!(progress_from_line("out_time_us=5", None), None);
        assert_eq!(progress_from_line("progress=end", None), Some(1.0));
        assert_eq!(progress_from_line("progress=continue", None), None);
        assert_eq!(conversion_time_limit(Some(1_000)).as_secs(), 120);
        assert_eq!(conversion_time_limit(Some(3_600_000)).as_secs(), 8 * 3600);
        assert_eq!(conversion_time_limit(Some(u64::MAX)).as_secs(), 12 * 3600);
        assert_eq!(conversion_time_limit(None).as_secs(), 3 * 3600);
    }
}

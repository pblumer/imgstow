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
}

//! Parsing of `vipsheader -a` and `ffprobe -print_format json` output.

use imgstow_domain::{CaptureTime, CaptureTimeSource};
use serde_json::Value;
use time::format_description::well_known::Rfc3339;
use time::macros::format_description;
use time::{OffsetDateTime, PrimitiveDateTime, UtcOffset};

/// Header fields reported by libvips. `orientation` is libvips' view: for
/// HEIF the decoder already applies the transformations and no orientation is
/// reported, for JPEG/TIFF/RAW it mirrors the EXIF value.
#[derive(Debug, Default, PartialEq)]
pub struct VipsHeader {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub orientation: Option<u16>,
}

pub fn parse_vipsheader(output: &str) -> VipsHeader {
    let mut header = VipsHeader::default();
    for line in output.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "width" => header.width = value.parse().ok().filter(|v| *v > 0),
            "height" => header.height = value.parse().ok().filter(|v| *v > 0),
            "orientation" => header.orientation = value.parse().ok().filter(|v| (1..=8).contains(v)),
            _ => {}
        }
    }
    header
}

#[derive(Debug, Default, PartialEq)]
pub struct VideoProbe {
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// Display rotation expressed as an EXIF orientation (1, 3, 6 or 8).
    pub orientation: Option<u16>,
    pub duration_ms: Option<u64>,
    /// Average frames per second.
    pub frame_rate: Option<f64>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub capture_time: Option<CaptureTime>,
    pub gps: Option<(f64, f64)>,
}

fn tag<'a>(tags: Option<&'a Value>, key: &str) -> Option<&'a str> {
    tags?
        .as_object()?
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))?
        .1
        .as_str()
}

fn short_text(value: Option<&str>) -> Option<String> {
    value
        .map(|v| {
            v.trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(40)
                .collect::<String>()
        })
        .filter(|v| !v.is_empty())
}

fn seconds_to_ms(value: Option<&Value>) -> Option<u64> {
    let secs: f64 = match value? {
        Value::String(s) => s.parse().ok()?,
        Value::Number(n) => n.as_f64()?,
        _ => return None,
    };
    (secs.is_finite() && (0.0..1e9).contains(&secs)).then(|| (secs * 1000.0).round() as u64)
}

/// A positive ratio as ffprobe writes it: `30000/1001`; `0/0` is unknown.
fn ratio(value: &str) -> Option<f64> {
    let (over, under) = value.split_once('/')?;
    let ratio = over.parse::<f64>().ok()? / under.parse::<f64>().ok()?;
    (ratio.is_finite() && ratio > 0.0).then_some(ratio)
}

/// Maps a display-matrix rotation (degrees counter-clockwise) to EXIF orientation.
fn rotation_to_orientation(degrees: f64) -> Option<u16> {
    let normalized = (degrees.round() as i64).rem_euclid(360);
    match normalized {
        0 => Some(1),
        90 => Some(8),
        180 => Some(3),
        270 => Some(6),
        _ => None,
    }
}

fn stream_rotation(stream: &Value) -> Option<f64> {
    if let Some(list) = stream.get("side_data_list").and_then(Value::as_array) {
        for item in list {
            if let Some(r) = item.get("rotation").and_then(Value::as_f64) {
                return Some(r);
            }
        }
    }
    // Older files and ffmpeg versions: `rotate` tag, clockwise degrees.
    tag(stream.get("tags"), "rotate")
        .and_then(|r| r.parse::<f64>().ok())
        .map(|r| -r)
}

/// Creation time from container tags. Apple's `creationdate` carries the local
/// offset and is preferred; `creation_time` is UTC.
fn container_time(format_tags: Option<&Value>, stream_tags: Option<&Value>) -> Option<CaptureTime> {
    const APPLE: &[time::format_description::FormatItem<'static>] =
        format_description!("[year]-[month]-[day]T[hour]:[minute]:[second][offset_hour sign:mandatory][offset_minute]");
    if let Some(value) = tag(format_tags, "com.apple.quicktime.creationdate") {
        let parsed = OffsetDateTime::parse(value, &Rfc3339).or_else(|_| OffsetDateTime::parse(value, APPLE));
        if let Ok(t) = parsed
            && plausible(t)
        {
            return Some(CaptureTime {
                local: PrimitiveDateTime::new(t.date(), t.time()),
                offset: Some(t.offset()),
                source: CaptureTimeSource::ContainerCreation,
            });
        }
    }
    let value = tag(format_tags, "creation_time").or_else(|| tag(stream_tags, "creation_time"))?;
    let t = OffsetDateTime::parse(value, &Rfc3339).ok().filter(|t| plausible(*t))?;
    Some(CaptureTime::from_utc(t, CaptureTimeSource::ContainerCreation))
}

/// Rejects the zero dates (1904/1970) that many devices write when the clock is unset.
fn plausible(t: OffsetDateTime) -> bool {
    t.to_offset(UtcOffset::UTC).year() > 1970
}

/// Parses an ISO 6709 location such as `+47.3769+008.5417/` or
/// `+47.3769+008.5417+0408.000/`.
pub fn parse_iso6709(value: &str) -> Option<(f64, f64)> {
    let value = value.trim().trim_end_matches('/');
    let mut numbers = Vec::new();
    let mut start = 0;
    for (i, c) in value.char_indices().skip(1) {
        if c == '+' || c == '-' {
            numbers.push(&value[start..i]);
            start = i;
        }
    }
    numbers.push(&value[start..]);
    let lat: f64 = numbers.first()?.parse().ok()?;
    let lon: f64 = numbers.get(1)?.parse().ok()?;
    ((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon) && (lat != 0.0 || lon != 0.0))
        .then_some((lat, lon))
}

pub fn parse_ffprobe(json: &str) -> Result<VideoProbe, String> {
    let root: Value = serde_json::from_str(json).map_err(|e| format!("unexpected ffprobe output: {e}"))?;
    let streams = root
        .get("streams")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let format = root.get("format");
    let is_cover = |s: &Value| s.pointer("/disposition/attached_pic").and_then(Value::as_i64) == Some(1);
    let video = streams
        .iter()
        .find(|s| s.get("codec_type").and_then(Value::as_str) == Some("video") && !is_cover(s));
    let audio = streams
        .iter()
        .find(|s| s.get("codec_type").and_then(Value::as_str) == Some("audio"));
    let Some(video) = video else {
        return Err("the file contains no video stream".into());
    };
    let format_tags = format.and_then(|f| f.get("tags"));
    let positive = |key: &str| video.get(key).and_then(Value::as_u64).is_some_and(|v| v > 0);
    if !positive("width") || !positive("height") {
        // e.g. a non-video file whose extension made ffprobe pick an image demuxer
        return Err("the file contains no decodable video stream".into());
    }
    let dim = |key: &str| {
        video
            .get(key)
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .filter(|v| *v > 0)
    };
    Ok(VideoProbe {
        width: dim("width"),
        height: dim("height"),
        orientation: stream_rotation(video).and_then(rotation_to_orientation),
        duration_ms: seconds_to_ms(format.and_then(|f| f.get("duration")))
            .or_else(|| seconds_to_ms(video.get("duration"))),
        frame_rate: video.get("avg_frame_rate").and_then(Value::as_str).and_then(ratio),
        video_codec: short_text(video.get("codec_name").and_then(Value::as_str)),
        audio_codec: short_text(audio.and_then(|a| a.get("codec_name")).and_then(Value::as_str)),
        capture_time: container_time(format_tags, video.get("tags")),
        gps: tag(format_tags, "com.apple.quicktime.location.ISO6709")
            .or_else(|| tag(format_tags, "location"))
            .and_then(parse_iso6709),
    })
}

/// Suffixes of FFmpeg decoders that wrap hardware which may be absent; they
/// do not count as a decoder for a codec.
const HARDWARE_DECODERS: &[&str] = &[
    "_cuvid",
    "_qsv",
    "_amf",
    "_v4l2m2m",
    "_mediacodec",
    "_rkmpp",
    "_mmal",
    "_vaapi",
    "_vdpau",
    "_videotoolbox",
    "_d3d11va",
    "_dxva2",
    "_vulkan",
    "_nvdec",
    "_oh",
];

/// Codec names with a software decoder, from `ffmpeg -hide_banner -decoders`.
/// A line names the decoder and, when it differs, the codec in a trailing
/// `(codec x)`. Returns `None` when the output has no decoder list.
pub fn parse_ffmpeg_decoders(output: &str) -> Option<std::collections::BTreeSet<String>> {
    let mut lines = output.lines().skip_while(|l| l.trim() != "------");
    lines.next()?;
    let mut codecs = std::collections::BTreeSet::new();
    for line in lines {
        let mut parts = line.split_whitespace();
        let (Some(flags), Some(name)) = (parts.next(), parts.next()) else {
            continue;
        };
        if flags.len() != 6 || !matches!(flags.as_bytes()[0], b'V' | b'A') {
            continue;
        }
        if HARDWARE_DECODERS.iter().any(|h| name.ends_with(h)) {
            continue;
        }
        let codec = line
            .trim_end()
            .strip_suffix(')')
            .and_then(|l| l.rsplit_once("(codec "))
            .map_or(name, |(_, c)| c);
        codecs.insert(codec.to_owned());
    }
    (!codecs.is_empty()).then_some(codecs)
}

/// Encoder names from `ffmpeg -hide_banner -encoders` (for example
/// `libx264`, `libvpx-vp9`, `aac`). Returns `None` when the output has no
/// encoder list.
pub fn parse_ffmpeg_encoders(output: &str) -> Option<std::collections::BTreeSet<String>> {
    let mut lines = output.lines().skip_while(|l| l.trim() != "------");
    lines.next()?;
    let names: std::collections::BTreeSet<String> = lines
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let flags = parts.next()?;
            let name = parts.next()?;
            (flags.len() == 6 && matches!(flags.as_bytes()[0], b'V' | b'A')).then(|| name.to_owned())
        })
        .collect();
    (!names.is_empty()).then_some(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vipsheader_fields() {
        let out = "width: 64\nheight: 48\nbands: 3\nexif-ifd0-Orientation: 6 (Right-top, Short)\norientation: 6\n";
        assert_eq!(
            parse_vipsheader(out),
            VipsHeader {
                width: Some(64),
                height: Some(48),
                orientation: Some(6)
            }
        );
        assert_eq!(parse_vipsheader("width: 0\norientation: 9\n"), VipsHeader::default());
    }

    #[test]
    fn iso6709_locations() {
        assert_eq!(parse_iso6709("+47.3769+008.5417/"), Some((47.3769, 8.5417)));
        assert_eq!(parse_iso6709("-33.8688+151.2093+0010.000/"), Some((-33.8688, 151.2093)));
        assert_eq!(parse_iso6709("+00.0000+000.0000/"), None);
        assert_eq!(parse_iso6709("garbage"), None);
    }

    #[test]
    fn rotation_mapping() {
        assert_eq!(rotation_to_orientation(90.0), Some(8));
        assert_eq!(rotation_to_orientation(-90.0), Some(6));
        assert_eq!(rotation_to_orientation(180.0), Some(3));
        assert_eq!(rotation_to_orientation(45.0), None);
    }

    #[test]
    fn ffprobe_prefers_apple_local_time_and_skips_cover_art() {
        let json = r#"{
          "streams": [
            {"codec_type": "video", "codec_name": "mjpeg", "width": 300, "height": 300, "disposition": {"attached_pic": 1}},
            {"codec_type": "video", "codec_name": "hevc", "width": 1920, "height": 1080,
             "side_data_list": [{"side_data_type": "Display Matrix", "rotation": -90}]},
            {"codec_type": "audio", "codec_name": "aac"}
          ],
          "format": {"duration": "12.345000", "tags": {
            "creation_time": "2022-05-01T10:20:30.000000Z",
            "com.apple.quicktime.creationdate": "2022-05-01T12:20:30+0200",
            "com.apple.quicktime.location.ISO6709": "+47.3769+008.5417+0408.000/"
          }}
        }"#;
        let p = parse_ffprobe(json).unwrap();
        assert_eq!((p.width, p.height, p.orientation), (Some(1920), Some(1080), Some(6)));
        assert_eq!(p.duration_ms, Some(12_345));
        assert_eq!(
            (p.video_codec.as_deref(), p.audio_codec.as_deref()),
            (Some("hevc"), Some("aac"))
        );
        let t = p.capture_time.unwrap();
        assert_eq!(
            (t.local_string(), t.offset_string()),
            ("2022-05-01T12:20:30".into(), Some("+02:00".into()))
        );
        assert_eq!(p.gps, Some((47.3769, 8.5417)));
    }

    #[test]
    fn ffprobe_rejects_zero_dates_and_audio_only_files() {
        let json = r#"{"streams": [{"codec_type": "video", "codec_name": "h264", "width": 2, "height": 2}],
                       "format": {"tags": {"creation_time": "1970-01-01T00:00:00.000000Z"}}}"#;
        assert_eq!(parse_ffprobe(json).unwrap().capture_time, None);
        assert!(parse_ffprobe(r#"{"streams": [{"codec_type": "audio"}], "format": {}}"#).is_err());
        let zero =
            r#"{"streams": [{"codec_type": "video", "codec_name": "mjpeg", "width": 0, "height": 0}], "format": {}}"#;
        assert!(parse_ffprobe(zero).is_err());
        assert!(parse_ffprobe("not json").is_err());
    }

    #[test]
    fn decoder_list_names_codecs_without_hardware_wrappers() {
        let out = "Decoders:\n V..... = Video\n ------\n VFS..D h264                 H.264 / AVC\n \
                   V..... libdav1d             dav1d AV1 decoder by VideoLAN (codec av1)\n \
                   V..... hevc_cuvid           Nvidia CUVID HEVC decoder (codec hevc)\n \
                   A....D aac                  AAC (Advanced Audio Coding)\n \
                   S..... ass                  ASS (Advanced SSA) subtitle\n";
        let codecs = parse_ffmpeg_decoders(out).unwrap();
        assert_eq!(codecs.into_iter().collect::<Vec<_>>(), ["aac", "av1", "h264"]);
        assert_eq!(parse_ffmpeg_decoders("ffmpeg: unknown option"), None);
    }

    #[test]
    fn encoder_list_names_encoders() {
        let out = "Encoders:\n V..... = Video\n ------\n V....D libx264              libx264 H.264 (codec h264)\n \
                   A....D aac                  AAC (Advanced Audio Coding)\n \
                   S..... ass                  ASS subtitle\n";
        let names = parse_ffmpeg_encoders(out).unwrap();
        assert_eq!(names.into_iter().collect::<Vec<_>>(), ["aac", "libx264"]);
        assert_eq!(parse_ffmpeg_encoders(""), None);
    }
}

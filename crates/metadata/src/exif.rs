//! EXIF extraction with kamadak-exif (pure Rust, no native code).

use exif::{Exif, In, Tag, Value};
use imgstow_domain::{CaptureTime, CaptureTimeSource};
use std::io::BufReader;
use std::path::Path;

/// Values taken from EXIF. Everything is optional; invalid values are dropped
/// and reported as warnings instead of failing the whole file.
#[derive(Debug, Default, PartialEq)]
pub struct ExifData {
    pub capture_time: Option<CaptureTime>,
    pub orientation: Option<u16>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens_model: Option<String>,
    pub gps: Option<(f64, f64)>,
    pub warnings: Vec<String>,
}

const MAX_TEXT_CHARS: usize = 120;

/// Reads EXIF from a JPEG, TIFF-based RAW, HEIF/AVIF, PNG or WebP file.
/// Returns `Ok(None)` when the file has no EXIF block.
pub fn read_file(path: &Path) -> std::io::Result<Option<ExifData>> {
    let file = std::fs::File::open(path)?;
    read_from(&mut BufReader::new(file))
}

/// Reads EXIF from a container (any of the formats of [`read_file`]).
pub fn read_from<R: std::io::BufRead + std::io::Seek>(mut reader: R) -> std::io::Result<Option<ExifData>> {
    let parsed = exif::Reader::new()
        .continue_on_error(true)
        .read_from_container(&mut reader);
    let mut partial_errors = Vec::new();
    let exif = match parsed {
        Ok(exif) => exif,
        Err(exif::Error::NotFound(_)) => return Ok(None),
        Err(exif::Error::Io(e)) => return Err(e),
        Err(e @ exif::Error::PartialResult(_)) => match e.distill_partial_result(|errs| {
            partial_errors.extend(errs.iter().map(|e| e.to_string()));
        }) {
            Ok(exif) => exif,
            Err(e) => return Ok(Some(failed(e))),
        },
        Err(e) => return Ok(Some(failed(e))),
    };
    let mut data = extract(&exif);
    if !partial_errors.is_empty() {
        data.warnings
            .push(format!("EXIF is partly damaged: {}", partial_errors.join("; ")));
    }
    Ok(Some(data))
}

fn failed(e: exif::Error) -> ExifData {
    ExifData {
        warnings: vec![format!("EXIF could not be read: {e}")],
        ..ExifData::default()
    }
}

fn ascii(exif: &Exif, tag: Tag) -> Option<String> {
    let field = exif.get_field(tag, In::PRIMARY)?;
    let Value::Ascii(values) = &field.value else {
        return None;
    };
    let raw = values.first()?;
    let text = String::from_utf8_lossy(raw);
    let text = text.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let clean: String = text.chars().filter(|c| !c.is_control()).take(MAX_TEXT_CHARS).collect();
    (!clean.is_empty()).then_some(clean)
}

fn uint(exif: &Exif, tag: Tag) -> Option<u32> {
    exif.get_field(tag, In::PRIMARY)?.value.get_uint(0)
}

fn degrees(exif: &Exif, value: Tag, reference: Tag, negative: &str) -> Option<f64> {
    let field = exif.get_field(value, In::PRIMARY)?;
    let Value::Rational(parts) = &field.value else {
        return None;
    };
    if parts.len() < 3 || parts.iter().take(3).any(|r| r.denom == 0) {
        return None;
    }
    let deg = parts[0].to_f64() + parts[1].to_f64() / 60.0 + parts[2].to_f64() / 3600.0;
    let sign = match ascii(exif, reference) {
        Some(r) if r.eq_ignore_ascii_case(negative) => -1.0,
        _ => 1.0,
    };
    Some(sign * deg)
}

fn extract(exif: &Exif) -> ExifData {
    let mut data = ExifData::default();

    let original = ascii(exif, Tag::DateTimeOriginal);
    let digitized = ascii(exif, Tag::DateTimeDigitized);
    data.capture_time = original
        .as_deref()
        .and_then(|t| {
            CaptureTime::from_exif(
                t,
                ascii(exif, Tag::OffsetTimeOriginal).as_deref(),
                CaptureTimeSource::ExifOriginal,
            )
        })
        .or_else(|| {
            digitized.as_deref().and_then(|t| {
                CaptureTime::from_exif(
                    t,
                    ascii(exif, Tag::OffsetTimeDigitized).as_deref(),
                    CaptureTimeSource::ExifDigitized,
                )
            })
        });
    if data.capture_time.is_none() && (original.is_some() || digitized.is_some()) {
        data.warnings
            .push("the EXIF capture time is not a valid date; it was ignored".into());
    }

    match uint(exif, Tag::Orientation) {
        Some(o @ 1..=8) => data.orientation = Some(o as u16),
        Some(other) => data
            .warnings
            .push(format!("invalid EXIF orientation {other} was ignored")),
        None => {}
    }
    data.width = uint(exif, Tag::PixelXDimension).filter(|v| *v > 0);
    data.height = uint(exif, Tag::PixelYDimension).filter(|v| *v > 0);
    data.camera_make = ascii(exif, Tag::Make);
    data.camera_model = ascii(exif, Tag::Model);
    data.lens_model = ascii(exif, Tag::LensModel);

    let lat = degrees(exif, Tag::GPSLatitude, Tag::GPSLatitudeRef, "S");
    let lon = degrees(exif, Tag::GPSLongitude, Tag::GPSLongitudeRef, "W");
    match (lat, lon) {
        (Some(lat), Some(lon)) if (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon) => {
            // 0/0 is the usual "no fix" placeholder of cameras and phones.
            if lat != 0.0 || lon != 0.0 {
                data.gps = Some((lat, lon));
            }
        }
        (Some(_), Some(_)) => data
            .warnings
            .push("GPS position is out of range and was ignored".into()),
        _ => {}
    }
    data
}

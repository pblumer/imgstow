//! EXIF extraction with kamadak-exif (pure Rust, no native code).

use crate::raw;
use exif::{Context, Exif, In, Tag, Value};
use imgstow_domain::{CaptureTime, CaptureTimeSource};
use std::io::{BufRead, BufReader, Cursor, Read, Seek};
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

/// Reads EXIF from a JPEG, HEIF/AVIF, PNG, WebP, TIFF or camera RAW file.
/// Returns `Ok(None)` when the file has no EXIF block.
pub fn read_file(path: &Path) -> std::io::Result<Option<ExifData>> {
    let file = std::fs::File::open(path)?;
    read_from(&mut BufReader::new(file))
}

/// Reads EXIF from a container (any of the formats of [`read_file`]). The
/// content decides, not the file name.
pub fn read_from<R: BufRead + Seek>(mut reader: R) -> std::io::Result<Option<ExifData>> {
    match raw::locate(&mut reader)? {
        Some(raw::Block::Tiff { own_magic }) => read_tiff(&mut reader, own_magic),
        Some(raw::Block::Jpeg(bytes)) => Ok(parse(|r| r.read_from_container(&mut Cursor::new(bytes)))?.map(finish)),
        Some(raw::Block::Canon { main, exif, gps }) => {
            // Three TIFF blocks; each holds its tags in its first directory.
            let mut errors = Vec::new();
            let mut read = |bytes: Option<Vec<u8>>| -> std::io::Result<Option<Exif>> {
                let Some(parsed) = bytes.map(|b| parse(|r| r.read_raw(b))).transpose()?.flatten() else {
                    return Ok(None);
                };
                match parsed {
                    Ok((exif, e)) => {
                        errors.extend(e);
                        Ok(Some(exif))
                    }
                    Err(e) => {
                        errors.push(e.to_string());
                        Ok(None)
                    }
                }
            };
            let blocks = Blocks {
                main: read(main)?,
                exif: read(exif)?,
                gps: read(gps)?,
                split: true,
            };
            Ok(Some(with_errors(extract(&blocks), &errors)))
        }
        None => {
            reader.rewind()?;
            Ok(parse(|r| r.read_from_container(&mut reader))?.map(finish))
        }
    }
}

/// How much of a TIFF-based file is read at first. Cameras write the tags in
/// front of the pixels, which need not be read for them.
const TIFF_HEAD_BYTES: u64 = 4 * 1024 * 1024;
/// Most that is read when the tags lie further back.
const TIFF_MAX_BYTES: u64 = 512 * 1024 * 1024;

/// TIFF and RAW formats built on it. `own_magic`: the format
/// has another magic number than TIFF's 42 (Olympus, Panasonic).
fn read_tiff<R: BufRead + Seek>(reader: &mut R, own_magic: bool) -> std::io::Result<Option<ExifData>> {
    let mut read = |limit: u64| -> std::io::Result<(bool, Vec<u8>)> {
        reader.rewind()?;
        let mut bytes = Vec::new();
        reader.by_ref().take(limit).read_to_end(&mut bytes)?;
        if own_magic {
            raw::restore_tiff_magic(&mut bytes);
        }
        Ok((bytes.len() as u64 == limit, bytes))
    };
    let (cut, head) = read(TIFF_HEAD_BYTES)?;
    let parsed = parse(|r| r.read_raw(head))?;
    if !cut || matches!(&parsed, Some(Ok((_, errors))) if errors.is_empty()) {
        return Ok(parsed.map(finish));
    }
    let (_, whole) = read(TIFF_MAX_BYTES)?;
    Ok(parse(|r| r.read_raw(whole))?.map(finish))
}

type Parsed = Result<(Exif, Vec<String>), exif::Error>;

/// Runs the parser; `None` without an EXIF block, non-fatal errors as text.
fn parse(run: impl FnOnce(&exif::Reader) -> Result<Exif, exif::Error>) -> std::io::Result<Option<Parsed>> {
    let mut reader = exif::Reader::new();
    reader.continue_on_error(true);
    let mut errors = Vec::new();
    match run(&reader) {
        Ok(exif) => Ok(Some(Ok((exif, errors)))),
        Err(exif::Error::NotFound(_)) => Ok(None),
        Err(exif::Error::Io(e)) => Err(e),
        Err(e @ exif::Error::PartialResult(_)) => {
            let distilled = e.distill_partial_result(|errs| errors.extend(errs.iter().map(|e| e.to_string())));
            Ok(Some(distilled.map(|exif| (exif, errors))))
        }
        Err(e) => Ok(Some(Err(e))),
    }
}

fn finish(parsed: Parsed) -> ExifData {
    match parsed {
        Ok((exif, errors)) => with_errors(
            extract(&Blocks {
                main: Some(exif),
                exif: None,
                gps: None,
                split: false,
            }),
            &errors,
        ),
        Err(e) => failed(e),
    }
}

fn with_errors(mut data: ExifData, errors: &[String]) -> ExifData {
    if !errors.is_empty() {
        data.warnings
            .push(format!("EXIF is partly damaged: {}", errors.join("; ")));
    }
    data
}

/// Where the tags are: all in one block, or split by kind (Canon CR3), where
/// every block has them in its first directory.
struct Blocks {
    main: Option<Exif>,
    exif: Option<Exif>,
    gps: Option<Exif>,
    split: bool,
}

impl Blocks {
    fn get(&self, tag: Tag) -> Option<&exif::Field> {
        if !self.split {
            return self.main.as_ref()?.get_field(tag, In::PRIMARY);
        }
        let block = match tag.context() {
            Context::Exif => &self.exif,
            Context::Gps => &self.gps,
            _ => &self.main,
        };
        block.as_ref()?.get_field(Tag(Context::Tiff, tag.number()), In::PRIMARY)
    }
}

fn failed(e: exif::Error) -> ExifData {
    ExifData {
        warnings: vec![format!("EXIF could not be read: {e}")],
        ..ExifData::default()
    }
}

fn ascii(exif: &Blocks, tag: Tag) -> Option<String> {
    let field = exif.get(tag)?;
    let Value::Ascii(values) = &field.value else {
        return None;
    };
    let raw = values.first()?;
    let text = String::from_utf8_lossy(raw);
    let text = text.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let clean: String = text.chars().filter(|c| !c.is_control()).take(MAX_TEXT_CHARS).collect();
    (!clean.is_empty()).then_some(clean)
}

fn uint(exif: &Blocks, tag: Tag) -> Option<u32> {
    exif.get(tag)?.value.get_uint(0)
}

fn degrees(exif: &Blocks, value: Tag, reference: Tag, negative: &str) -> Option<f64> {
    let field = exif.get(value)?;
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

fn extract(exif: &Blocks) -> ExifData {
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

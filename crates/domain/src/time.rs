//! Capture time with provenance. EXIF times are local wall-clock times with an
//! optional offset; an unknown offset is kept as unknown and never guessed.

use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, PrimitiveDateTime, UtcOffset, format_description::FormatItem, macros::format_description};
use utoipa::ToSchema;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CaptureTimeSource {
    /// EXIF DateTimeOriginal.
    ExifOriginal,
    /// EXIF DateTimeDigitized (used when DateTimeOriginal is absent).
    ExifDigitized,
    /// Video container creation time (usually UTC).
    ContainerCreation,
    /// File modification time; a fallback with low reliability.
    FileModified,
    /// No usable time in the original or file system; time of cataloging.
    Cataloged,
    /// `photoTakenTime` of a Google Takeout JSON sidecar, when the original
    /// had no time of its own (ADR 0051).
    Takeout,
    /// `exif:DateTimeOriginal` or `photoshop:DateCreated` of an XMP sidecar,
    /// for example a time changed in Apple Photos (ADR 0052).
    XmpSidecar,
}

impl CaptureTimeSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ExifOriginal => "exif_original",
            Self::ExifDigitized => "exif_digitized",
            Self::ContainerCreation => "container_creation",
            Self::FileModified => "file_modified",
            Self::Cataloged => "cataloged",
            Self::Takeout => "takeout",
            Self::XmpSidecar => "xmp_sidecar",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "exif_original" => Self::ExifOriginal,
            "exif_digitized" => Self::ExifDigitized,
            "container_creation" => Self::ContainerCreation,
            "file_modified" => Self::FileModified,
            "cataloged" => Self::Cataloged,
            "takeout" => Self::Takeout,
            "xmp_sidecar" => Self::XmpSidecar,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureTime {
    /// Wall-clock time at the place of capture (or UTC for container times).
    pub local: PrimitiveDateTime,
    /// UTC offset if known.
    pub offset: Option<UtcOffset>,
    pub source: CaptureTimeSource,
}

const LOCAL_FMT: &[FormatItem<'static>] = format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]");
const EXIF_FMT: &[FormatItem<'static>] = format_description!("[year]:[month]:[day] [hour]:[minute]:[second]");
const OFFSET_FMT: &[FormatItem<'static>] = format_description!("[offset_hour sign:mandatory]:[offset_minute]");

impl CaptureTime {
    /// Parses an EXIF date time ("YYYY:MM:DD HH:MM:SS") and optional EXIF
    /// offset ("+HH:MM"). Returns `None` for empty or invalid placeholders
    /// such as "0000:00:00 00:00:00".
    pub fn from_exif(datetime: &str, offset: Option<&str>, source: CaptureTimeSource) -> Option<Self> {
        let datetime = datetime.trim().trim_end_matches('\0');
        let local = PrimitiveDateTime::parse(datetime, EXIF_FMT).ok()?;
        if local.year() < 1826 {
            // Before the oldest known photograph: certainly a placeholder.
            return None;
        }
        let offset = offset.and_then(|o| UtcOffset::parse(o.trim().trim_end_matches('\0'), OFFSET_FMT).ok());
        Some(Self { local, offset, source })
    }

    /// Parses an XMP date (ISO 8601): `YYYY-MM-DDThh:mm`, optional seconds and
    /// fraction, optional `Z` or `±hh:mm`. Dates without a time are too vague
    /// for a capture time and give `None`.
    pub fn from_xmp(value: &str, source: CaptureTimeSource) -> Option<Self> {
        let value = value.trim();
        let (date, rest) = value.split_once('T')?;
        let (clock, offset) = match rest.find(['Z', '+', '-']) {
            Some(at) => (&rest[..at], Some(&rest[at..])),
            None => (rest, None),
        };
        let clock = clock.split('.').next()?;
        let clock = match clock.len() {
            5 => format!("{clock}:00"),
            8 => clock.to_owned(),
            _ => return None,
        };
        let local = PrimitiveDateTime::parse(&format!("{date}T{clock}"), LOCAL_FMT).ok()?;
        if local.year() < 1826 {
            return None;
        }
        let offset = match offset {
            None => None,
            Some("Z") => Some(UtcOffset::UTC),
            Some(o) => Some(UtcOffset::parse(o, OFFSET_FMT).ok()?),
        };
        Some(Self { local, offset, source })
    }

    pub fn from_utc(value: OffsetDateTime, source: CaptureTimeSource) -> Self {
        Self::from_instant(value.to_offset(UtcOffset::UTC), source)
    }

    /// Keeps the instant's own offset, e.g. a file time converted to the local
    /// time zone that applied at that instant.
    pub fn from_instant(value: OffsetDateTime, source: CaptureTimeSource) -> Self {
        Self {
            local: PrimitiveDateTime::new(value.date(), value.time()),
            offset: Some(value.offset()),
            source,
        }
    }

    /// Local wall-clock time as `YYYY-MM-DDTHH:MM:SS`.
    pub fn local_string(&self) -> String {
        self.local.format(LOCAL_FMT).unwrap_or_default()
    }

    pub fn offset_string(&self) -> Option<String> {
        self.offset.and_then(|o| o.format(OFFSET_FMT).ok())
    }

    /// Sort key in UTC. With an unknown offset the local time is used as an
    /// approximation; this is surfaced to the user through `offset == None`.
    pub fn sort_key(&self) -> String {
        let utc = match self.offset {
            Some(offset) => self.local.assume_offset(offset).to_offset(UtcOffset::UTC),
            None => self.local.assume_utc(),
        };
        PrimitiveDateTime::new(utc.date(), utc.time())
            .format(LOCAL_FMT)
            .unwrap_or_default()
    }

    pub fn parse_local(value: &str) -> Option<PrimitiveDateTime> {
        PrimitiveDateTime::parse(value, LOCAL_FMT).ok()
    }

    pub fn parse_offset(value: &str) -> Option<UtcOffset> {
        UtcOffset::parse(value, OFFSET_FMT).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_xmp_dates() {
        let s = CaptureTimeSource::XmpSidecar;
        let t = CaptureTime::from_xmp("2019-06-03T18:15:00+02:00", s).unwrap();
        assert_eq!(
            (t.local_string(), t.offset_string()),
            ("2019-06-03T18:15:00".into(), Some("+02:00".into()))
        );
        let t = CaptureTime::from_xmp("2019-06-03T18:15", s).unwrap();
        assert_eq!((t.local_string(), t.offset), ("2019-06-03T18:15:00".into(), None));
        let t = CaptureTime::from_xmp("2019-06-03T18:15:00.25Z", s).unwrap();
        assert_eq!(t.offset, Some(UtcOffset::UTC));
        let t = CaptureTime::from_xmp("2019-06-03T18:15:00-05:00", s).unwrap();
        assert_eq!(t.offset_string().as_deref(), Some("-05:00"));
        for bad in [
            "2019-06-03",
            "1800-01-01T00:00:00",
            "2019-13-03T18:15:00",
            "x",
            "2019-06-03T18:15:00+2",
        ] {
            assert!(CaptureTime::from_xmp(bad, s).is_none(), "{bad}");
        }
    }

    #[test]
    fn parses_exif_with_and_without_offset() {
        let t = CaptureTime::from_exif("2023:07:14 18:30:05", Some("+02:00"), CaptureTimeSource::ExifOriginal).unwrap();
        assert_eq!(t.local_string(), "2023-07-14T18:30:05");
        assert_eq!(t.offset_string().as_deref(), Some("+02:00"));
        assert_eq!(t.sort_key(), "2023-07-14T16:30:05");

        let t = CaptureTime::from_exif("2023:07:14 18:30:05", None, CaptureTimeSource::ExifOriginal).unwrap();
        assert_eq!(t.offset, None);
        assert_eq!(t.sort_key(), "2023-07-14T18:30:05");
    }

    #[test]
    fn rejects_placeholders_and_garbage() {
        assert!(CaptureTime::from_exif("0000:00:00 00:00:00", None, CaptureTimeSource::ExifOriginal).is_none());
        assert!(CaptureTime::from_exif("    :  :     :  :  ", None, CaptureTimeSource::ExifOriginal).is_none());
        assert!(CaptureTime::from_exif("2023:13:40 25:00:00", None, CaptureTimeSource::ExifOriginal).is_none());
    }

    #[test]
    fn invalid_offset_is_treated_as_unknown() {
        let t =
            CaptureTime::from_exif("2023:07:14 18:30:05", Some("garbage"), CaptureTimeSource::ExifOriginal).unwrap();
        assert_eq!(t.offset, None);
    }
}

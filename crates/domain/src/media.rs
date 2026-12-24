//! Media classification. Classification is by file extension only; content is
//! validated later by the decoders, which may still reject a file.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    Image,
    /// Digital camera raw data. Not the same as an image: requires development.
    Raw,
    Video,
}

impl MediaKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Raw => "raw",
            Self::Video => "video",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "image" => Some(Self::Image),
            "raw" => Some(Self::Raw),
            "video" => Some(Self::Video),
            _ => None,
        }
    }
}

/// Container/file format as recognised from the extension. Codec information
/// for video is a separate property obtained by probing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MediaFormat {
    Jpeg,
    Png,
    Webp,
    Tiff,
    Heif,
    Avif,
    Gif,
    Dng,
    Cr2,
    Cr3,
    Nef,
    Arw,
    Raf,
    Orf,
    Rw2,
    Mp4,
    Mov,
    Mkv,
    Webm,
    Avi,
}

const TABLE: &[(&str, MediaFormat)] = &[
    ("jpg", MediaFormat::Jpeg),
    ("jpeg", MediaFormat::Jpeg),
    ("jpe", MediaFormat::Jpeg),
    ("png", MediaFormat::Png),
    ("webp", MediaFormat::Webp),
    ("tif", MediaFormat::Tiff),
    ("tiff", MediaFormat::Tiff),
    ("heic", MediaFormat::Heif),
    ("heif", MediaFormat::Heif),
    ("hif", MediaFormat::Heif),
    ("avif", MediaFormat::Avif),
    ("gif", MediaFormat::Gif),
    ("dng", MediaFormat::Dng),
    ("cr2", MediaFormat::Cr2),
    ("cr3", MediaFormat::Cr3),
    ("nef", MediaFormat::Nef),
    ("arw", MediaFormat::Arw),
    ("raf", MediaFormat::Raf),
    ("orf", MediaFormat::Orf),
    ("rw2", MediaFormat::Rw2),
    ("mp4", MediaFormat::Mp4),
    ("m4v", MediaFormat::Mp4),
    ("mov", MediaFormat::Mov),
    ("mkv", MediaFormat::Mkv),
    ("webm", MediaFormat::Webm),
    ("avi", MediaFormat::Avi),
];

impl MediaFormat {
    /// Recognises a media format from a file name. Returns `None` for files
    /// that are not media handled by imgstow.
    pub fn from_file_name(name: &str) -> Option<Self> {
        let (_, ext) = name.rsplit_once('.')?;
        if ext.is_empty() || ext.len() > 5 {
            return None;
        }
        let ext = ext.to_ascii_lowercase();
        TABLE.iter().find(|(e, _)| *e == ext).map(|(_, f)| *f)
    }

    pub fn kind(self) -> MediaKind {
        use MediaFormat::*;
        match self {
            Jpeg | Png | Webp | Tiff | Heif | Avif | Gif => MediaKind::Image,
            Dng | Cr2 | Cr3 | Nef | Arw | Raf | Orf | Rw2 => MediaKind::Raw,
            Mp4 | Mov | Mkv | Webm | Avi => MediaKind::Video,
        }
    }

    pub fn as_str(self) -> &'static str {
        use MediaFormat::*;
        match self {
            Jpeg => "jpeg",
            Png => "png",
            Webp => "webp",
            Tiff => "tiff",
            Heif => "heif",
            Avif => "avif",
            Gif => "gif",
            Dng => "dng",
            Cr2 => "cr2",
            Cr3 => "cr3",
            Nef => "nef",
            Arw => "arw",
            Raf => "raf",
            Orf => "orf",
            Rw2 => "rw2",
            Mp4 => "mp4",
            Mov => "mov",
            Mkv => "mkv",
            Webm => "webm",
            Avi => "avi",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        TABLE.iter().map(|(_, f)| *f).find(|f| f.as_str() == value)
    }

    /// Formats that carry EXIF in a container the metadata reader understands.
    pub fn may_contain_exif(self) -> bool {
        use MediaFormat::*;
        self.kind() == MediaKind::Raw || matches!(self, Jpeg | Png | Webp | Tiff | Heif | Avif)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_by_extension_case_insensitive() {
        assert_eq!(MediaFormat::from_file_name("IMG_0001.JPG"), Some(MediaFormat::Jpeg));
        assert_eq!(MediaFormat::from_file_name("a.b.heic"), Some(MediaFormat::Heif));
        assert_eq!(
            MediaFormat::from_file_name("clip.MOV").map(|f| f.kind()),
            Some(MediaKind::Video)
        );
        assert_eq!(
            MediaFormat::from_file_name("DSC_1.NEF").map(|f| f.kind()),
            Some(MediaKind::Raw)
        );
        assert_eq!(MediaFormat::from_file_name("notes.txt"), None);
        assert_eq!(MediaFormat::from_file_name("jpg"), None);
        assert_eq!(MediaFormat::from_file_name("trailing."), None);
    }

    #[test]
    fn as_str_roundtrips() {
        for (_, f) in TABLE {
            assert_eq!(MediaFormat::parse(f.as_str()), Some(*f));
        }
    }
}

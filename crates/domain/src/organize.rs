//! Virtual organisation of assets: ratings, favourites, pick/reject flags and
//! hierarchical tags. None of it touches the original files.

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;
use utoipa::ToSchema;

/// Pick/reject decision while culling.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Flag {
    #[default]
    None,
    Pick,
    Reject,
}

impl Flag {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Pick => "pick",
            Self::Reject => "reject",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "none" => Some(Self::None),
            "pick" => Some(Self::Pick),
            "reject" => Some(Self::Reject),
            _ => None,
        }
    }
}

/// Star rating 0 (unrated) to 5.
pub const MAX_RATING: u8 = 5;

/// Longest tag path and segment, in characters; deepest hierarchy.
pub const MAX_TAG_CHARS: usize = 300;
pub const MAX_TAG_SEGMENT_CHARS: usize = 100;
pub const MAX_TAG_DEPTH: usize = 10;

/// A hierarchical tag such as `Travel/Italy/Rome`: `/`-separated segments,
/// each trimmed, non-empty and free of control characters. Stored in NFC.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TagPath(String);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TagError {
    #[error("a tag must not be empty")]
    Empty,
    #[error("tag segments must not be empty (check for '//' or a leading or trailing '/')")]
    EmptySegment,
    #[error("tags must not contain control characters")]
    ControlCharacter,
    #[error("a tag may have at most {MAX_TAG_DEPTH} levels")]
    TooDeep,
    #[error("a tag may have at most {MAX_TAG_CHARS} characters and {MAX_TAG_SEGMENT_CHARS} per level")]
    TooLong,
}

impl TagPath {
    pub fn new(value: &str) -> Result<Self, TagError> {
        let normalized: String = value.nfc().collect();
        if normalized.trim().is_empty() {
            return Err(TagError::Empty);
        }
        if normalized.chars().any(char::is_control) {
            return Err(TagError::ControlCharacter);
        }
        let segments: Vec<&str> = normalized.split('/').map(str::trim).collect();
        if segments.iter().any(|s| s.is_empty()) {
            return Err(TagError::EmptySegment);
        }
        if segments.len() > MAX_TAG_DEPTH {
            return Err(TagError::TooDeep);
        }
        if segments.iter().any(|s| s.chars().count() > MAX_TAG_SEGMENT_CHARS) {
            return Err(TagError::TooLong);
        }
        let path = segments.join("/");
        if path.chars().count() > MAX_TAG_CHARS {
            return Err(TagError::TooLong);
        }
        Ok(Self(path))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Identity of a tag within a library: case-insensitive, so `rome` and
    /// `Rome` are the same tag (the first spelling is kept for display).
    pub fn key(&self) -> String {
        self.0.to_lowercase()
    }
}

/// Most characters of an album or album folder name.
pub const MAX_ALBUM_NAME_CHARS: usize = 200;
/// Most levels of album folders above an album.
pub const MAX_ALBUM_DEPTH: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AlbumNameError {
    #[error("an album name must not be empty")]
    Empty,
    #[error("album names must not contain control characters")]
    ControlCharacter,
    #[error("an album name may have at most {MAX_ALBUM_NAME_CHARS} characters")]
    TooLong,
}

/// Name of an album or album folder: NFC, trimmed, without control
/// characters. Unique among siblings, case-insensitively ([`AlbumName::key`]).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AlbumName(String);

impl AlbumName {
    pub fn new(value: &str) -> Result<Self, AlbumNameError> {
        let normalized: String = value.nfc().collect();
        let name = normalized.trim();
        if name.is_empty() {
            return Err(AlbumNameError::Empty);
        }
        if name.chars().any(char::is_control) {
            return Err(AlbumNameError::ControlCharacter);
        }
        if name.chars().count() > MAX_ALBUM_NAME_CHARS {
            return Err(AlbumNameError::TooLong);
        }
        Ok(Self(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn key(&self) -> String {
        self.0.to_lowercase()
    }
}

impl std::fmt::Display for TagPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_trimmed_and_normalized() {
        let tag = TagPath::new("  Reisen / Italien/Rom ").unwrap();
        assert_eq!(tag.as_str(), "Reisen/Italien/Rom");
        assert_eq!(tag.key(), "reisen/italien/rom");
        let nfd = TagPath::new("Cafe\u{0301}").unwrap();
        assert_eq!(nfd.as_str(), "Caf\u{00e9}");
        assert_eq!(nfd.key(), TagPath::new("CAF\u{00c9}").unwrap().key());
    }

    #[test]
    fn invalid_tags_are_refused() {
        assert_eq!(TagPath::new("   "), Err(TagError::Empty));
        assert_eq!(TagPath::new("a//b"), Err(TagError::EmptySegment));
        assert_eq!(TagPath::new("/a"), Err(TagError::EmptySegment));
        assert_eq!(TagPath::new("a/ /b"), Err(TagError::EmptySegment));
        assert_eq!(TagPath::new("a\nb"), Err(TagError::ControlCharacter));
        assert_eq!(TagPath::new(&["x"; 11].join("/")), Err(TagError::TooDeep));
        assert_eq!(TagPath::new(&"x".repeat(101)), Err(TagError::TooLong));
        assert_eq!(TagPath::new(&vec!["y".repeat(99); 4].join("/")), Err(TagError::TooLong));
        assert!(TagPath::new(&vec!["y".repeat(99); 3].join("/")).is_ok());
    }

    #[test]
    fn flags_round_trip() {
        for flag in [Flag::None, Flag::Pick, Flag::Reject] {
            assert_eq!(Flag::parse(flag.as_str()), Some(flag));
        }
        assert_eq!(Flag::parse("maybe"), None);
    }

    #[test]
    fn album_names_are_trimmed_and_checked() {
        let name = AlbumName::new("  Ferie\u{0301}n 2024 ").unwrap();
        assert_eq!(name.as_str(), "Ferién 2024");
        assert_eq!(AlbumName::new("A/B").unwrap().key(), "a/b");
        assert_eq!(AlbumName::new("  "), Err(AlbumNameError::Empty));
        assert_eq!(AlbumName::new("a\tb"), Err(AlbumNameError::ControlCharacter));
        assert_eq!(AlbumName::new(&"x".repeat(201)), Err(AlbumNameError::TooLong));
        assert!(AlbumName::new(&"x".repeat(200)).is_ok());
    }
}

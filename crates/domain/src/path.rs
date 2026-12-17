//! Validated relative paths of media below a storage root.
//!
//! The stored path is the exact name found on the storage (needed to open the
//! file again). A separate collision key (NFC + lowercase) detects names that
//! differ only by Unicode normalisation or letter case, which collide on
//! macOS/Windows file systems.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RelativePathError {
    #[error("path is empty")]
    Empty,
    #[error("path must be relative")]
    Absolute,
    #[error("path contains a forbidden component ('.', '..' or empty)")]
    ForbiddenComponent,
    #[error("path contains a NUL character")]
    Nul,
    #[error("path is too long ({0} bytes)")]
    TooLong(usize),
}

/// Maximum accepted length of a relative path in bytes.
pub const MAX_RELATIVE_PATH_BYTES: usize = 4096;

/// A relative path using `/` as separator that cannot escape its root.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RelativeMediaPath(String);

impl RelativeMediaPath {
    pub fn new(value: impl Into<String>) -> Result<Self, RelativePathError> {
        let value = value.into();
        if value.is_empty() {
            return Err(RelativePathError::Empty);
        }
        if value.len() > MAX_RELATIVE_PATH_BYTES {
            return Err(RelativePathError::TooLong(value.len()));
        }
        if value.contains('\0') {
            return Err(RelativePathError::Nul);
        }
        if value.starts_with('/') || looks_like_windows_absolute(&value) {
            return Err(RelativePathError::Absolute);
        }
        for component in value.split('/') {
            if component.is_empty() || component == "." || component == ".." {
                return Err(RelativePathError::ForbiddenComponent);
            }
        }
        Ok(Self(value))
    }

    /// Builds a relative path from platform path components.
    pub fn from_components<'a>(components: impl IntoIterator<Item = &'a str>) -> Result<Self, RelativePathError> {
        let joined: Vec<&str> = components.into_iter().collect();
        if joined.iter().any(|c| c.contains('/')) {
            return Err(RelativePathError::ForbiddenComponent);
        }
        Self::new(joined.join("/"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn components(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }

    pub fn file_name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or(&self.0)
    }

    /// Folder that contains the file, relative to the root (`""` at the top level).
    pub fn parent(&self) -> &str {
        self.0.rsplit_once('/').map_or("", |(parent, _)| parent)
    }

    /// Key for collision detection: Unicode NFC and lowercase.
    pub fn collision_key(&self) -> String {
        self.0.nfc().collect::<String>().to_lowercase()
    }
}

impl TryFrom<String> for RelativeMediaPath {
    type Error = RelativePathError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<RelativeMediaPath> for String {
    fn from(value: RelativeMediaPath) -> Self {
        value.0
    }
}

fn looks_like_windows_absolute(value: &str) -> bool {
    let bytes = value.as_bytes();
    (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':') || value.starts_with("\\\\")
}

/// Returns true for names reserved on Windows (CON, PRN, AUX, NUL, COM1-9,
/// LPT1-9, also with an extension). Relevant when imgstow writes files.
pub fn is_windows_reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end().to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && matches!(stem.as_bytes()[3], b'1'..=b'9'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parent_folder() {
        assert_eq!(RelativeMediaPath::new("a.jpg").unwrap().parent(), "");
        assert_eq!(
            RelativeMediaPath::new("2024/Ferien/a.jpg").unwrap().parent(),
            "2024/Ferien"
        );
    }

    #[test]
    fn rejects_traversal_and_absolute_paths() {
        assert_eq!(
            RelativeMediaPath::new("../x.jpg"),
            Err(RelativePathError::ForbiddenComponent)
        );
        assert_eq!(
            RelativeMediaPath::new("a/../../x.jpg"),
            Err(RelativePathError::ForbiddenComponent)
        );
        assert_eq!(
            RelativeMediaPath::new("a//x.jpg"),
            Err(RelativePathError::ForbiddenComponent)
        );
        assert_eq!(
            RelativeMediaPath::new("./x.jpg"),
            Err(RelativePathError::ForbiddenComponent)
        );
        assert_eq!(RelativeMediaPath::new("/etc/passwd"), Err(RelativePathError::Absolute));
        assert_eq!(RelativeMediaPath::new("C:/x.jpg"), Err(RelativePathError::Absolute));
        assert_eq!(RelativeMediaPath::new("a\0b"), Err(RelativePathError::Nul));
        assert_eq!(RelativeMediaPath::new(""), Err(RelativePathError::Empty));
        assert!(RelativeMediaPath::new("2024/Ferien/IMG 1.jpg").is_ok());
        assert!(
            RelativeMediaPath::new("..hidden.jpg").is_ok(),
            "dots inside names are allowed"
        );
    }

    #[test]
    fn collision_key_detects_case_and_normalisation_variants() {
        let nfd = RelativeMediaPath::new("Fe\u{0301}rien/A.JPG").unwrap();
        let nfc = RelativeMediaPath::new("F\u{00e9}rien/a.jpg").unwrap();
        assert_ne!(nfd, nfc);
        assert_eq!(nfd.collision_key(), nfc.collision_key());
    }

    #[test]
    fn detects_windows_reserved_names() {
        assert!(is_windows_reserved_name("CON"));
        assert!(is_windows_reserved_name("nul.jpg"));
        assert!(is_windows_reserved_name("com1.txt"));
        assert!(!is_windows_reserved_name("console.jpg"));
        assert!(!is_windows_reserved_name("com0"));
    }
}

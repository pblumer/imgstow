//! Filter rules of a scan (LIB-01.4): which files below a storage root are
//! cataloged. Patterns are globs over the path relative to the root, with `/`
//! as separator:
//!
//! * `*` matches any characters except `/`,
//! * `**` matches any characters including `/` (a whole `**/` segment may
//!   also match nothing, so `**/x` matches `x` too),
//! * `?` matches one character except `/`,
//! * every other character matches itself, ignoring ASCII case.
//!
//! A pattern without `/` applies to the name at any depth (`*.tmp` is the same
//! as `**/*.tmp`). A file is cataloged when it matches no exclude pattern and,
//! if include patterns are given, at least one of them. A folder is left out
//! entirely when an exclude pattern matches it as a whole (`Private` or
//! `Private/**`), so it is not even read.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Most patterns in one list.
pub const MAX_FILTER_PATTERNS: usize = 100;
/// Most characters of one pattern.
pub const MAX_PATTERN_CHARS: usize = 500;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ScanFilter {
    /// Only files matching one of these are cataloged (empty: every file).
    pub include: Vec<String>,
    /// Files and folders matching one of these are left out.
    pub exclude: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct FilterError(String);

impl ScanFilter {
    pub fn is_empty(&self) -> bool {
        self.include.is_empty() && self.exclude.is_empty()
    }

    /// Trims patterns, drops empty lines and duplicates, and checks them.
    pub fn normalized(self) -> Result<Self, FilterError> {
        Ok(Self {
            include: patterns("include", self.include)?,
            exclude: patterns("exclude", self.exclude)?,
        })
    }

    /// True when the file at `path` (relative, `/`-separated) is cataloged.
    pub fn accepts_file(&self, path: &str) -> bool {
        if self.exclude.iter().any(|p| matches_pattern(p, path)) {
            return false;
        }
        self.include.is_empty() || self.include.iter().any(|p| matches_pattern(p, path))
    }

    /// True when the folder at `path` is left out with everything below it.
    pub fn excludes_folder(&self, path: &str) -> bool {
        self.exclude.iter().any(|p| {
            let p = p.strip_suffix("/**").unwrap_or(p);
            matches_pattern(p, path)
        })
    }

    /// True when a file at `path` lies in a left-out folder or is left out itself.
    pub fn leaves_out(&self, path: &str) -> bool {
        if !self.accepts_file(path) {
            return true;
        }
        let mut end = 0;
        while let Some(i) = path[end..].find('/') {
            end += i;
            if self.excludes_folder(&path[..end]) {
                return true;
            }
            end += 1;
        }
        false
    }
}

fn patterns(name: &str, values: Vec<String>) -> Result<Vec<String>, FilterError> {
    let mut out: Vec<String> = Vec::new();
    for value in values {
        let value = value.trim().trim_start_matches("./").trim_start_matches('/').to_owned();
        if value.is_empty() {
            continue;
        }
        if value.chars().count() > MAX_PATTERN_CHARS || value.chars().any(char::is_control) || value.contains('\\') {
            return Err(FilterError(format!(
                "{name}: patterns have at most {MAX_PATTERN_CHARS} characters, use '/' as separator and no control characters"
            )));
        }
        if value.split('/').any(|s| s == "..") {
            return Err(FilterError(format!("{name}: '..' is not allowed in a pattern")));
        }
        if !out.contains(&value) {
            out.push(value);
        }
    }
    if out.len() > MAX_FILTER_PATTERNS {
        return Err(FilterError(format!(
            "{name} may hold at most {MAX_FILTER_PATTERNS} patterns"
        )));
    }
    Ok(out)
}

/// Matches a pattern against a relative path (see the module documentation).
pub fn matches_pattern(pattern: &str, path: &str) -> bool {
    if pattern.contains('/') {
        glob(pattern.as_bytes(), path.as_bytes())
    } else {
        // A name pattern: the last segment at any depth.
        let name = path.rsplit('/').next().unwrap_or(path);
        glob(pattern.as_bytes(), name.as_bytes())
    }
}

/// Glob match by recursion over (pattern, text) positions; failed positions are
/// remembered, so the work is bounded by pattern length × text length.
fn glob(p: &[u8], s: &[u8]) -> bool {
    let mut failed = std::collections::HashSet::new();
    glob_at(p, s, 0, 0, &mut failed)
}

fn glob_at(p: &[u8], s: &[u8], pi: usize, si: usize, failed: &mut std::collections::HashSet<(usize, usize)>) -> bool {
    if failed.contains(&(pi, si)) {
        return false;
    }
    let found = if pi == p.len() {
        si == s.len()
    } else if p[pi..].starts_with(b"**/") && (pi == 0 || p[pi - 1] == b'/') {
        // Zero or more whole folders.
        glob_at(p, s, pi + 3, si, failed) || (si..s.len()).any(|k| s[k] == b'/' && glob_at(p, s, pi + 3, k + 1, failed))
    } else if p[pi..].starts_with(b"**") {
        (si..=s.len()).any(|k| glob_at(p, s, pi + 2, k, failed))
    } else if p[pi] == b'*' {
        let end = s[si..].iter().position(|&c| c == b'/').map_or(s.len(), |i| si + i);
        (si..=end).any(|k| glob_at(p, s, pi + 1, k, failed))
    } else if si == s.len() {
        false
    } else if p[pi] == b'?' {
        s[si] != b'/' && glob_at(p, s, pi + 1, si + 1, failed)
    } else {
        p[pi].eq_ignore_ascii_case(&s[si]) && glob_at(p, s, pi + 1, si + 1, failed)
    };
    if !found {
        failed.insert((pi, si));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter(include: &[&str], exclude: &[&str]) -> ScanFilter {
        ScanFilter {
            include: include.iter().map(|s| (*s).to_owned()).collect(),
            exclude: exclude.iter().map(|s| (*s).to_owned()).collect(),
        }
        .normalized()
        .unwrap()
    }

    #[test]
    fn globs_match_names_and_paths() {
        assert!(
            matches_pattern("*.jpg", "a/b/IMG_1.JPG"),
            "names at any depth, ASCII case ignored"
        );
        assert!(!matches_pattern("*.jpg", "a/b/IMG_1.jpeg"));
        assert!(matches_pattern("2024/*.jpg", "2024/x.jpg"));
        assert!(!matches_pattern("2024/*.jpg", "2024/sub/x.jpg"), "* stops at /");
        assert!(matches_pattern("2024/**/*.jpg", "2024/sub/deeper/x.jpg"));
        assert!(matches_pattern("2024/**/*.jpg", "2024/x.jpg"), "**/ may be empty");
        assert!(matches_pattern("**/Private/**", "a/Private/b.jpg"));
        assert!(matches_pattern("**/Private/**", "Private/b.jpg"));
        assert!(matches_pattern("IMG_????.jpg", "IMG_0001.jpg"));
        assert!(!matches_pattern("IMG_????.jpg", "IMG_001.jpg"));
        assert!(matches_pattern("a*b*c", "aXXbYYc"));
        assert!(!matches_pattern("a*b*c", "aXXbYY"));
        assert!(matches_pattern("**", "anything/at/all"));
        assert!(!matches_pattern("x/?", "x//"), "? is not a separator");
    }

    #[test]
    fn files_and_folders_are_left_out() {
        let f = filter(&[], &["Private", "*.tmp", "Exports/**"]);
        assert!(f.excludes_folder("Private"));
        assert!(f.excludes_folder("Exports"));
        assert!(!f.excludes_folder("2024"));
        assert!(!f.accepts_file("2024/x.tmp"));
        assert!(f.leaves_out("Private/a.jpg"));
        assert!(f.leaves_out("Exports/2024/a.jpg"));
        assert!(
            !f.leaves_out("2024/Private.jpg"),
            "a file named like the folder pattern"
        );
        let only = filter(&["*.jpg", "*.heic"], &["**/thumbs/**"]);
        assert!(only.accepts_file("a/b.heic"));
        assert!(!only.accepts_file("a/b.png"));
        assert!(only.leaves_out("a/thumbs/b.jpg"));
        assert!(ScanFilter::default().accepts_file("x.png"));
    }

    #[test]
    fn patterns_are_normalized_and_checked() {
        let f = filter(&[" ./*.jpg ", "", "*.jpg"], &["/Private"]);
        assert_eq!(f.include, vec!["*.jpg".to_owned()]);
        assert_eq!(f.exclude, vec!["Private".to_owned()]);
        let bad = |exclude: &str| {
            ScanFilter {
                include: Vec::new(),
                exclude: vec![exclude.to_owned()],
            }
            .normalized()
            .is_err()
        };
        assert!(bad("a\\b"));
        assert!(bad("../x"));
        assert!(bad("a\u{7}"));
        assert!(bad(&"x".repeat(MAX_PATTERN_CHARS + 1)));
    }
}

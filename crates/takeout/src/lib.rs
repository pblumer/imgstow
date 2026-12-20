//! Google Takeout exports (IMP-03, ADR 0051): recognising an export, safe
//! extraction of its archives, and its JSON sidecars and albums.
//!
//! Everything here reads untrusted files: archives and JSON written by
//! another program. Nothing is executed or interpreted beyond the documented
//! fields, and every limit is checked while reading.

pub mod archive;
pub mod sidecar;

use imgstow_application::takeout::{SidecarMatch, TakeoutFile, TakeoutIndex, TakeoutSource};
use imgstow_application::{AppError, AppResult};
use imgstow_domain::{MediaFormat, MediaKind};
use sidecar::{Sidecar, SidecarName};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Most bytes of a JSON file read while indexing.
const MAX_JSON_BYTES: u64 = 1 << 20;
/// Folders deeper than this below the Google Photos folder are not read.
const MAX_DEPTH: usize = 16;
/// JSON files read per folder while recognising an export.
const PROBE_JSON: usize = 40;

/// Whether an archive entry is extracted: media and JSON below `Takeout/`.
pub fn is_wanted(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("Takeout/") else {
        return false;
    };
    let name = rest.rsplit('/').next().unwrap_or(rest);
    !name.starts_with('.')
        && (name.to_ascii_lowercase().ends_with(".json") || MediaFormat::from_file_name(name).is_some())
}

/// Takeout archive parts in a folder: `takeout-*.zip|.tgz|.tar.gz`, sorted.
fn archive_parts(folder: &Path) -> Vec<PathBuf> {
    let mut parts: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.to_ascii_lowercase().starts_with("takeout") && archive::archive_kind(n).is_some())
        })
        .collect();
    parts.sort();
    parts
}

fn subfolders(dir: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect();
    dirs.sort();
    dirs
}

fn read_json(path: &Path) -> Option<Vec<u8>> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    (meta.is_file() && meta.len() <= MAX_JSON_BYTES).then(|| std::fs::read(path).ok())?
}

/// Whether a folder holds JSON sidecars of Google Photos media.
fn has_media_sidecars(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().to_ascii_lowercase().ends_with(".json"))
        .take(PROBE_JSON)
        .any(|e| read_json(&e.path()).is_some_and(|b| matches!(sidecar::parse(&b), Sidecar::Media(_))))
}

/// A Google Photos folder: it, or one of its folders, holds media sidecars.
fn is_photos_root(dir: &Path) -> bool {
    has_media_sidecars(dir) || subfolders(dir).iter().take(200).any(|d| has_media_sidecars(d))
}

/// What a source folder holds: Takeout archives, an extracted Takeout export
/// (the folder itself, `Takeout/<Google Photos>` in it, or its Google Photos
/// folder), or neither.
pub fn detect(folder: &Path) -> TakeoutSource {
    let parts = archive_parts(folder);
    if !parts.is_empty() {
        return TakeoutSource::Archives(parts);
    }
    let takeout = folder.join("Takeout");
    let mut candidates = Vec::new();
    if takeout.is_dir() {
        candidates.extend(subfolders(&takeout));
    }
    if folder.file_name().is_some_and(|n| n == "Takeout") {
        candidates.extend(subfolders(folder));
    }
    for candidate in candidates {
        if is_photos_root(&candidate) {
            return TakeoutSource::Folder(candidate);
        }
    }
    // The Google Photos folder itself, or one album or year folder.
    if subfolders(folder).iter().take(200).any(|d| has_media_sidecars(d)) || has_media_sidecars(folder) {
        return TakeoutSource::Folder(folder.to_path_buf());
    }
    TakeoutSource::None
}

/// Reads the sidecars and albums of an extracted Google Photos folder.
/// Keys are media paths relative to `root`, with `/`.
pub fn index(root: &Path) -> AppResult<TakeoutIndex> {
    if !root.is_dir() {
        return Err(AppError::NotFound(format!("'{}' is not a folder", root.display())));
    }
    let mut out = TakeoutIndex::default();
    let mut stack = vec![(root.to_path_buf(), String::new(), 0usize)];
    while let Some((dir, rel, depth)) = stack.pop() {
        let mut media = Vec::new();
        let mut sidecars = Vec::new();
        let mut contents: HashMap<String, sidecar::MediaSidecar> = HashMap::new();
        let mut album = None;
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else { continue };
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            if kind.is_dir() {
                if depth < MAX_DEPTH {
                    let child = if rel.is_empty() {
                        name.clone()
                    } else {
                        format!("{rel}/{name}")
                    };
                    stack.push((entry.path(), child, depth + 1));
                }
            } else if kind.is_file() {
                if name.to_ascii_lowercase().ends_with(".json") {
                    match read_json(&entry.path()).map(|b| sidecar::parse(&b)) {
                        Some(Sidecar::Media(m)) => {
                            sidecars.push(SidecarName {
                                file_name: name.clone(),
                                title: m.title.clone(),
                            });
                            contents.insert(name, m);
                        }
                        Some(Sidecar::Album(title)) if !rel.is_empty() => album = Some(title),
                        _ => {}
                    }
                } else if MediaFormat::from_file_name(&name).is_some() {
                    media.push(name);
                }
            }
        }
        if album.is_some() {
            out.albums += 1;
        }
        media.sort();
        sidecars.sort_by(|a, b| a.file_name.cmp(&b.file_name));
        let matches = sidecar::match_folder(&media, &sidecars, |n| {
            MediaFormat::from_file_name(n).is_some_and(|f| f.kind() == MediaKind::Video)
        });
        for (name, matched) in media.into_iter().zip(matches) {
            let info = match &matched {
                SidecarMatch::Found(file) => contents.get(file).cloned().unwrap_or_default(),
                _ => sidecar::MediaSidecar::default(),
            };
            let key = if rel.is_empty() { name } else { format!("{rel}/{name}") };
            out.files.insert(
                key,
                TakeoutFile {
                    sidecar: matched,
                    taken_at: info.taken_at,
                    gps: info.gps,
                    description: info.description,
                    favorite: info.favorite,
                    trashed: info.trashed,
                    album: album.clone(),
                },
            );
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(dir: &Path, rel: &str, bytes: &[u8]) {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    const SIDE: &str = r#"{"title":"a.jpg","photoTakenTime":{"timestamp":"1567500000"},"favorited":true}"#;

    #[test]
    fn recognises_exports() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(detect(dir.path()), TakeoutSource::None);
        let photos = dir.path().join("Takeout/Google Fotos");
        put(&photos, "Fotos von 2019/a.jpg", b"a");
        put(&photos, "Fotos von 2019/a.jpg.json", SIDE.as_bytes());
        assert_eq!(detect(dir.path()), TakeoutSource::Folder(photos.clone()));
        assert_eq!(
            detect(&dir.path().join("Takeout")),
            TakeoutSource::Folder(photos.clone())
        );
        assert_eq!(detect(&photos), TakeoutSource::Folder(photos.clone()));
        put(dir.path(), "takeout-20240101T000000Z-002.zip", b"");
        put(dir.path(), "takeout-20240101T000000Z-001.zip", b"");
        put(dir.path(), "other.zip", b"");
        let TakeoutSource::Archives(parts) = detect(dir.path()) else {
            panic!()
        };
        assert_eq!(parts.len(), 2);
        assert!(parts[0].ends_with("takeout-20240101T000000Z-001.zip"));
        // An ordinary folder with JSON of another kind is no export.
        let plain = tempfile::tempdir().unwrap();
        put(plain.path(), "x/a.jpg", b"a");
        put(plain.path(), "x/package.json", br#"{"name":"x"}"#);
        assert_eq!(detect(plain.path()), TakeoutSource::None);
    }

    #[test]
    fn indexes_sidecars_and_albums() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        put(root, "Photos from 2019/a.jpg", b"a");
        put(root, "Photos from 2019/a.jpg.json", SIDE.as_bytes());
        put(root, "Photos from 2019/b.png", b"b");
        put(root, "Trip/a.jpg", b"a");
        put(root, "Trip/a.jpg.supplemental-metadata.json", SIDE.as_bytes());
        put(root, "Trip/metadata.json", br#"{"title":"Trip to Rome"}"#);
        let index = index(root).unwrap();
        assert_eq!(index.albums, 1);
        let a = &index.files["Photos from 2019/a.jpg"];
        assert_eq!(a.sidecar, SidecarMatch::Found("a.jpg.json".into()));
        assert_eq!(
            (a.taken_at, a.favorite, a.album.as_deref()),
            (Some(1_567_500_000), true, None)
        );
        assert_eq!(index.files["Photos from 2019/b.png"].sidecar, SidecarMatch::Missing);
        assert_eq!(index.files["Trip/a.jpg"].album.as_deref(), Some("Trip to Rome"));
    }

    #[test]
    fn wanted_entries() {
        assert!(is_wanted("Takeout/Google Photos/2019/a.jpg"));
        assert!(is_wanted("Takeout/Google Photos/2019/a.jpg.json"));
        assert!(!is_wanted("Takeout/Mail/all.mbox"));
        assert!(!is_wanted("Other/a.jpg"));
        assert!(!is_wanted("Takeout/Google Photos/.hidden.jpg"));
    }
}

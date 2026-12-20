//! Safe extraction of Takeout archives (ZIP, gzip-compressed tar).
//!
//! Archives are untrusted input. Only regular files below `Takeout/` that are
//! media or JSON are written; everything else is ignored or refused:
//! - paths are checked component by component: no absolute paths, no `..`,
//!   no drive letters or backslashes, bounded depth and length;
//! - links, devices and directories in the archive are never created;
//! - files are created new below a folder imgstow made, never followed or
//!   replaced;
//! - every file is bounded in size, and its real size is counted while
//!   writing (headers may lie);
//! - a ZIP entry that expands far beyond its compressed size is refused
//!   (zip bomb); for tar the whole stream is checked the same way;
//! - all parts together stay within a byte budget (the free space).
//!
//! The same path in several parts is kept once when the content is equal;
//! different content under the same path is kept as `name [part N].ext`.

use crate::is_wanted;
use flate2::read::GzDecoder;
use imgstow_application::takeout::{ExtractLimits, ExtractReport};
use imgstow_application::{AppError, AppResult};
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// Refusals kept in the report (the count covers all).
const MAX_REPORTED: usize = 200;
const MAX_DEPTH: usize = 24;
const MAX_COMPONENT_BYTES: usize = 255;

/// The kind of an archive, from its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    Zip,
    TarGz,
}

pub fn archive_kind(name: &str) -> Option<ArchiveKind> {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".zip") {
        Some(ArchiveKind::Zip)
    } else if lower.ends_with(".tgz") || lower.ends_with(".tar.gz") {
        Some(ArchiveKind::TarGz)
    } else {
        None
    }
}

/// The components of an entry path when it is safe to write below the
/// destination; `None` otherwise.
pub fn safe_components(name: &str) -> Option<Vec<&str>> {
    if name.starts_with('/') || name.contains('\\') || name.contains('\0') {
        return None;
    }
    let parts: Vec<&str> = name.split('/').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() || parts.len() > MAX_DEPTH {
        return None;
    }
    for part in &parts {
        let bad = *part == "."
            || *part == ".."
            || part.contains(':')
            || part.len() > MAX_COMPONENT_BYTES
            || part.chars().any(char::is_control);
        if bad {
            return None;
        }
    }
    Some(parts)
}

struct Extraction<'a> {
    dest: &'a Path,
    limits: ExtractLimits,
    report: ExtractReport,
    entries: u64,
    part: usize,
}

impl Extraction<'_> {
    fn refuse(&mut self, entry: &str, reason: &str) {
        self.report.refused_count += 1;
        if self.report.refused.len() < MAX_REPORTED {
            self.report
                .refused
                .push((entry.chars().take(300).collect(), reason.to_owned()));
        }
    }

    /// Checks an entry before reading it. `Ok(Some(path))` to extract,
    /// `Ok(None)` to skip, `Err` to stop everything.
    fn admit(&mut self, name: &str, regular: bool, size: u64) -> AppResult<Option<PathBuf>> {
        self.entries += 1;
        if self.entries > self.limits.max_entries {
            return Err(AppError::InvalidInput(format!(
                "the archives hold more than {} entries",
                self.limits.max_entries
            )));
        }
        let Some(parts) = safe_components(name) else {
            self.refuse(name, "unsafe path");
            return Ok(None);
        };
        if !regular {
            // Directories are made as needed; links and devices never.
            return Ok(None);
        }
        let joined = parts.join("/");
        if !is_wanted(&joined) {
            self.report.ignored += 1;
            return Ok(None);
        }
        let json = joined.to_ascii_lowercase().ends_with(".json");
        let max = if json {
            self.limits.max_json_bytes
        } else {
            self.limits.max_file_bytes
        };
        if size > max {
            self.refuse(name, "larger than allowed");
            return Ok(None);
        }
        if self.report.bytes.saturating_add(size) > self.limits.max_total_bytes {
            return Err(AppError::Conflict(format!(
                "the archives need more space than is free: more than {} bytes",
                self.limits.max_total_bytes
            )));
        }
        let mut path = self.dest.to_path_buf();
        for part in parts {
            path.push(part);
        }
        Ok(Some(path))
    }

    /// Writes one entry (at most `max` bytes) and places it; returns the
    /// bytes written.
    fn write(&mut self, name: &str, path: &Path, reader: &mut dyn Read, declared: u64) -> AppResult<u64> {
        let parent = path.parent().expect("entries have a folder");
        std::fs::create_dir_all(parent).map_err(|e| io_error("cannot create a folder", e))?;
        let temp = parent.join(format!(
            ".imgstow-{}.part",
            self.report.files + self.report.repeated + 1
        ));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|e| io_error("cannot create a file", e))?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; 256 << 10];
        let mut written = 0u64;
        let result = (|| -> io::Result<()> {
            loop {
                let n = reader.read(&mut buffer)?;
                if n == 0 {
                    return Ok(());
                }
                written += n as u64;
                if written > declared {
                    return Err(io::Error::other("the entry is larger than its header says"));
                }
                hasher.update(&buffer[..n]);
                file.write_all(&buffer[..n])?;
            }
        })();
        drop(file);
        if let Err(err) = result {
            let _ = std::fs::remove_file(&temp);
            self.refuse(name, &format!("cannot be read: {err}"));
            return Ok(0);
        }
        if written != declared {
            let _ = std::fs::remove_file(&temp);
            self.refuse(name, "shorter than its header says");
            return Ok(0);
        }
        let sha = hex::encode(hasher.finalize());
        match place(&temp, path, &sha, self.part) {
            Ok(Placed::New) => {
                self.report.files += 1;
                self.report.bytes += written;
                Ok(written)
            }
            Ok(Placed::Repeated) => {
                self.report.repeated += 1;
                Ok(0)
            }
            Ok(Placed::Renamed) => {
                self.report.files += 1;
                self.report.bytes += written;
                self.refuse(
                    name,
                    "a different file has the same path in another part; kept under another name",
                );
                Ok(written)
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                let _ = std::fs::remove_file(&temp);
                self.refuse(name, &err.to_string());
                Ok(0)
            }
            Err(err) => {
                let _ = std::fs::remove_file(&temp);
                Err(io_error("cannot place a file", err))
            }
        }
    }
}

enum Placed {
    New,
    Repeated,
    Renamed,
}

/// Moves a written file to its place without replacing anything. The
/// extraction folder is imgstow's own and written by one extraction at a
/// time, so a check before the rename is enough (and works on file systems
/// without hard links).
fn place(temp: &Path, path: &Path, sha: &str, part: usize) -> io::Result<Placed> {
    if std::fs::symlink_metadata(path).is_err() {
        std::fs::rename(temp, path)?;
        return Ok(Placed::New);
    }
    if file_sha(path)? == sha {
        std::fs::remove_file(temp)?;
        return Ok(Placed::Repeated);
    }
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], &name[dot..]),
        _ => (name, ""),
    };
    let other = path.with_file_name(format!("{stem} [part {}]{ext}", part + 1));
    if std::fs::symlink_metadata(&other).is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "the file is in the archives more than twice",
        ));
    }
    std::fs::rename(temp, &other)?;
    Ok(Placed::Renamed)
}

fn file_sha(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 << 10];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            return Ok(hex::encode(hasher.finalize()));
        }
        hasher.update(&buffer[..n]);
    }
}

fn io_error(what: &str, err: io::Error) -> AppError {
    AppError::Internal(format!("{what}: {err}"))
}

/// Counts the bytes read from the compressed file (tar.gz ratio check).
struct Counting<R> {
    inner: R,
    count: std::rc::Rc<std::cell::Cell<u64>>,
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.count.set(self.count.get() + n as u64);
        Ok(n)
    }
}

/// Extracts the wanted entries of all parts into `dest` (an empty folder
/// imgstow created). Fails on unreadable archives and when the budget or
/// the entry limit is exceeded; single bad entries are refused and listed.
pub fn extract(parts: &[PathBuf], dest: &Path, limits: ExtractLimits) -> AppResult<ExtractReport> {
    let mut run = Extraction {
        dest,
        limits,
        report: ExtractReport::default(),
        entries: 0,
        part: 0,
    };
    for (index, part) in parts.iter().enumerate() {
        run.part = index;
        let name = part
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("archive")
            .to_owned();
        match archive_kind(&name) {
            Some(ArchiveKind::Zip) => extract_zip(&mut run, part, &name)?,
            Some(ArchiveKind::TarGz) => extract_tar_gz(&mut run, part, &name)?,
            None => return Err(AppError::InvalidInput(format!("'{name}' is not a ZIP or TGZ archive"))),
        }
    }
    Ok(run.report)
}

fn extract_zip(run: &mut Extraction<'_>, part: &Path, label: &str) -> AppResult<()> {
    let file = File::open(part).map_err(|e| io_error(&format!("cannot open '{label}'"), e))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| AppError::InvalidInput(format!("'{label}' is not a readable ZIP archive: {e}")))?;
    for index in 0..archive.len() {
        let mut entry = match archive.by_index(index) {
            Ok(entry) => entry,
            Err(err) => {
                run.refuse(&format!("{label} #{index}"), &format!("cannot be read: {err}"));
                continue;
            }
        };
        let Ok(name) = entry.name().map(|n| n.into_owned()) else {
            run.refuse(&format!("{label} #{index}"), "unsafe path");
            continue;
        };
        let regular = entry.is_file() && !entry.is_symlink();
        let (size, compressed) = (entry.size(), entry.compressed_size());
        let Some(path) = run.admit(&name, regular, size)? else {
            continue;
        };
        if size > run.limits.ratio_floor_bytes && size / compressed.max(1) > run.limits.max_ratio {
            run.refuse(&name, "expands far beyond its compressed size");
            continue;
        }
        run.write(&name, &path, &mut entry, size)?;
    }
    Ok(())
}

fn extract_tar_gz(run: &mut Extraction<'_>, part: &Path, label: &str) -> AppResult<()> {
    let file = File::open(part).map_err(|e| io_error(&format!("cannot open '{label}'"), e))?;
    let compressed = std::rc::Rc::new(std::cell::Cell::new(0u64));
    let counting = Counting {
        inner: std::io::BufReader::new(file),
        count: compressed.clone(),
    };
    let mut archive = tar::Archive::new(GzDecoder::new(counting));
    let entries = archive
        .entries()
        .map_err(|e| AppError::InvalidInput(format!("'{label}' is not a readable TGZ archive: {e}")))?;
    let mut expanded = 0u64;
    for entry in entries {
        let mut entry =
            entry.map_err(|e| AppError::InvalidInput(format!("'{label}' is not a readable TGZ archive: {e}")))?;
        let header = entry.header();
        let kind = header.entry_type();
        let regular = kind.is_file();
        let size = entry.size();
        let Ok(name) = std::str::from_utf8(&entry.path_bytes()).map(str::to_owned) else {
            run.refuse(&format!("{label}: (name not UTF-8)"), "unsafe path");
            continue;
        };
        if kind.is_symlink() || kind.is_hard_link() {
            run.refuse(&name, "links are not extracted");
            continue;
        }
        expanded = expanded.saturating_add(size);
        if expanded > run.limits.ratio_floor_bytes && expanded / compressed.get().max(1) > run.limits.max_ratio {
            return Err(AppError::InvalidInput(format!(
                "'{label}' expands far beyond its compressed size"
            )));
        }
        let Some(path) = run.admit(&name, regular, size)? else {
            continue;
        };
        run.write(&name, &path, &mut entry, size)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;

    fn zip_file(dir: &Path, name: &str, entries: &[(&str, &[u8])]) -> PathBuf {
        let path = dir.join(name);
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        for (entry, bytes) in entries {
            zip.start_file(*entry, SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
        path
    }

    #[test]
    fn paths_are_checked() {
        assert!(safe_components("Takeout/Google Photos/a.jpg").is_some());
        for bad in [
            "/etc/passwd",
            "../x.jpg",
            "Takeout/../../x.jpg",
            "C:/x.jpg",
            "a\\b.jpg",
            "a/./b.jpg",
            "",
        ] {
            assert!(safe_components(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn extracts_wanted_entries_and_refuses_tricks() {
        let dir = tempfile::tempdir().unwrap();
        let one = zip_file(
            dir.path(),
            "takeout-001.zip",
            &[
                ("Takeout/Google Photos/Photos from 2019/a.jpg", b"photo a"),
                ("Takeout/Google Photos/Photos from 2019/a.jpg.json", b"{}"),
                ("Takeout/Google Photos/../../evil.jpg", b"evil"),
                ("Takeout/Mail/inbox.mbox", b"mail"),
                ("elsewhere/b.jpg", b"not in Takeout"),
            ],
        );
        let two = zip_file(
            dir.path(),
            "takeout-002.zip",
            &[
                ("Takeout/Google Photos/Photos from 2019/a.jpg", b"photo a"),
                ("Takeout/Google Photos/Album/a.jpg", b"other a"),
                ("Takeout/Google Photos/Photos from 2019/a.jpg.json", b"{\"x\":1}"),
            ],
        );
        let dest = dir.path().join("out");
        std::fs::create_dir(&dest).unwrap();
        let report = extract(&[one, two], &dest, ExtractLimits::default()).unwrap();
        assert_eq!(report.files, 4, "{report:?}");
        assert_eq!(report.repeated, 1);
        assert_eq!(report.ignored, 2);
        assert!(
            report
                .refused
                .iter()
                .any(|(n, r)| n.contains("evil") && r == "unsafe path")
        );
        assert!(!dir.path().join("evil.jpg").exists());
        let year = dest.join("Takeout/Google Photos/Photos from 2019");
        assert_eq!(std::fs::read(year.join("a.jpg")).unwrap(), b"photo a");
        // Different content under one path: both kept.
        assert!(year.join("a.jpg [part 2].json").exists());
        assert!(
            std::fs::read_dir(&year)
                .unwrap()
                .all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".part"))
        );
    }

    #[test]
    fn zip_bombs_and_budgets_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let zeros = vec![0u8; 4 << 20];
        let bomb = zip_file(
            dir.path(),
            "takeout-bomb.zip",
            &[("Takeout/Google Photos/x/zeros.jpg", &zeros)],
        );
        let dest = dir.path().join("out");
        std::fs::create_dir(&dest).unwrap();
        let limits = ExtractLimits {
            ratio_floor_bytes: 1 << 20,
            max_ratio: 50,
            ..ExtractLimits::default()
        };
        let report = extract(std::slice::from_ref(&bomb), &dest, limits).unwrap();
        assert_eq!(report.files, 0);
        assert!(report.refused[0].1.contains("expands"));
        let tight = ExtractLimits {
            max_total_bytes: 1000,
            ..ExtractLimits::default()
        };
        let refused = extract(&[bomb], &dest, tight);
        assert!(matches!(refused, Err(AppError::Conflict(_))), "{refused:?}");
    }

    #[test]
    fn tar_links_are_not_extracted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("takeout-001.tgz");
        {
            let gz = flate2::write::GzEncoder::new(File::create(&path).unwrap(), flate2::Compression::default());
            let mut tar = tar::Builder::new(gz);
            let mut header = tar::Header::new_gnu();
            header.set_size(7);
            header.set_mode(0o644);
            header.set_cksum();
            tar.append_data(&mut header, "Takeout/Google Photos/y/a.jpg", &b"photo a"[..])
                .unwrap();
            let mut link = tar::Header::new_gnu();
            link.set_entry_type(tar::EntryType::Symlink);
            link.set_size(0);
            link.set_cksum();
            tar.append_link(&mut link, "Takeout/Google Photos/y/b.jpg", "/etc/passwd")
                .unwrap();
            tar.into_inner().unwrap().finish().unwrap();
        }
        let dest = dir.path().join("out");
        std::fs::create_dir(&dest).unwrap();
        let report = extract(&[path], &dest, ExtractLimits::default()).unwrap();
        assert_eq!(report.files, 1, "{report:?}");
        assert!(report.refused.iter().any(|(_, r)| r.contains("links")));
        assert!(!dest.join("Takeout/Google Photos/y/b.jpg").exists());
    }
}

//! Export of edited photos (EDIT-01; ADR 0035). Selected photos are rendered
//! at full resolution with their edits applied, optionally shrunk, and encoded
//! as JPEG, PNG, TIFF or WebP with an embedded sRGB profile. Every export goes
//! into a new folder outside the library folders, written under a hidden
//! `.partial` name and renamed when complete, so no existing file, and never
//! an original, can be replaced. Metadata is not embedded: on request a
//! standard XMP sidecar is written next to each picture (rating, keywords,
//! capture time, descriptive fields; GPS only when asked for).

use crate::error::{AppError, AppResult};
use crate::export::{safe_name, xml_escape};
use crate::model::{AssetDetail, Export, ExportKind, ExportStatus, IssueSeverity, Job, JobKind, JobProgress};
use crate::ports::ExportWrite;
use crate::service::{App, MAX_BATCH_ITEMS};
use imgstow_domain::{
    AssetId, CaptureTimeSource, EditRecipe, EditVariantId, ExportId, JobId, JobStatus, LibraryId, MediaKind,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use time::OffsetDateTime;
use time::macros::format_description;
use tokio_util::sync::CancellationToken;
use utoipa::ToSchema;

/// File format of exported photos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PhotoFormat {
    Jpeg,
    Png,
    Tiff,
    Webp,
}

impl PhotoFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::Tiff => "tif",
            Self::Webp => "webp",
        }
    }
    /// Formats whose quality setting is used (lossy).
    pub fn is_lossy(self) -> bool {
        matches!(self, Self::Jpeg | Self::Webp)
    }
    /// Formats that can keep 16 bits per channel.
    pub fn has_16_bit(self) -> bool {
        matches!(self, Self::Png | Self::Tiff)
    }
}

/// How a picture is encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct PhotoEncoding {
    pub format: PhotoFormat,
    /// 1 to 100; used for JPEG and WebP.
    pub quality: u8,
    /// Longer edge in pixels after cropping; `None` keeps the full size.
    /// Pictures are never enlarged.
    pub max_edge: Option<u32>,
    /// 16 bits per channel (PNG and TIFF only).
    pub sixteen_bit: bool,
}

/// Smallest and largest `max_edge`.
pub const PHOTO_EXPORT_EDGES: std::ops::RangeInclusive<u32> = 16..=65_535;

/// One photo to export, with the variant to apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PhotoExportItem {
    pub asset: AssetId,
    /// The edit variant to apply; when absent, the most recently changed
    /// variant of the photo (the unedited picture when it has none).
    #[serde(default)]
    pub variant: Option<EditVariantId>,
}

/// What to export and how.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PhotoExportRequest {
    /// Absolute path of an existing folder outside the library folders; the
    /// pictures are written into a new folder inside it.
    pub parent: String,
    pub items: Vec<PhotoExportItem>,
    pub encoding: PhotoEncoding,
    /// Write an XMP sidecar next to each picture (default false).
    #[serde(default)]
    pub sidecars: bool,
    /// Include the GPS position in the sidecars (default false).
    #[serde(default)]
    pub include_gps: bool,
}

impl PhotoExportRequest {
    fn check(&self) -> AppResult<()> {
        let e = &self.encoding;
        if self.items.is_empty() || self.items.len() > MAX_BATCH_ITEMS {
            return Err(AppError::InvalidInput(format!(
                "choose 1 to {MAX_BATCH_ITEMS} photos to export"
            )));
        }
        if !(1..=100).contains(&e.quality) {
            return Err(AppError::InvalidInput("quality must be between 1 and 100".into()));
        }
        if let Some(edge) = e.max_edge
            && !PHOTO_EXPORT_EDGES.contains(&edge)
        {
            return Err(AppError::InvalidInput(format!(
                "the size must be between {} and {} pixels",
                PHOTO_EXPORT_EDGES.start(),
                PHOTO_EXPORT_EDGES.end()
            )));
        }
        if e.sixteen_bit && !e.format.has_16_bit() {
            return Err(AppError::InvalidInput("16 bits per channel need PNG or TIFF".into()));
        }
        if self.include_gps && !self.sidecars {
            return Err(AppError::InvalidInput(
                "GPS positions are only written into sidecars".into(),
            ));
        }
        Ok(())
    }
}

impl App {
    /// Starts an export of rendered photos into a new folder inside `parent`.
    pub async fn start_photo_export(&self, library: LibraryId, request: PhotoExportRequest) -> AppResult<Export> {
        request.check()?;
        let lib = self.require_library(library).await?;
        let assets: Vec<AssetId> = request.items.iter().map(|i| i.asset).collect();
        self.require_own(library, &assets, &[]).await?;
        let (parent, parent_str) = self.export_parent(&request.parent).await?;
        let running = self.inner.catalog.exports_with_status(ExportStatus::Running).await?;
        if running.iter().any(|e| e.library_id == library) {
            return Err(AppError::Conflict(
                "an export of this library is already running".into(),
            ));
        }
        self.inner.storage.probe_writable(&parent).await?;

        let id = ExportId::new();
        let partial = format!(".imgstow-export-{id}.partial");
        let dir = self.inner.storage.create_export_dir(&parent, &partial).await?;
        let now = OffsetDateTime::now_utc();
        let job = Job {
            id: JobId::new(),
            kind: JobKind::PhotoExport,
            library_id: library,
            storage_root_id: None,
            status: JobStatus::Running,
            discovered: request.items.len() as u64,
            processed: 0,
            added: 0,
            updated: 0,
            unchanged: 0,
            missing: 0,
            error_count: 0,
            warning_count: 0,
            message: None,
            created_at: now,
            finished_at: None,
        };
        self.inner.catalog.create_job(&job).await?;
        let export = Export {
            id,
            library_id: library,
            job_id: job.id,
            kind: ExportKind::Photos,
            parent: parent_str,
            folder: partial,
            status: ExportStatus::Running,
            include_trashed: false,
            include_originals: false,
            assets: 0,
            files: 0,
            bytes: 0,
            message: None,
            created_at: now,
            finished_at: None,
        };
        if let Err(err) = self.inner.catalog.insert_export(&export).await {
            let _ = self.inner.storage.remove_partial_export(&dir).await;
            return Err(err);
        }
        self.inner
            .catalog
            .append_audit(
                "photo_export.start",
                &id.to_string(),
                json!({
                    "library": library.to_string(),
                    "photos": request.items.len(),
                    "format": request.encoding.format,
                    "max_edge": request.encoding.max_edge,
                    "sidecars": request.sidecars,
                    "include_gps": request.include_gps,
                }),
            )
            .await?;
        self.publish_job(job.id).await;
        let cancel = self.register_job(job.id)?;
        let app = self.clone();
        let started = export.clone();
        let final_name = format!(
            "imgstow-photos-{}-{}",
            safe_name(&lib.name, "library"),
            crate::localtime::to_local(now)
                .format(format_description!("[year]-[month]-[day]-[hour][minute][second]"))
                .unwrap_or_default()
        );
        tokio::spawn(async move {
            let mut progress = JobProgress {
                discovered: request.items.len() as u64,
                ..JobProgress::default()
            };
            let mut export = started;
            let outcome = app
                .write_photos(&mut export, &dir, &request, &mut progress, &cancel)
                .await;
            app.finish_export(export, &dir, &final_name, outcome, &cancel, progress)
                .await;
            app.unregister_job(job.id);
        });
        Ok(export)
    }

    async fn write_photos(
        &self,
        export: &mut Export,
        dir: &Path,
        request: &PhotoExportRequest,
        progress: &mut JobProgress,
        cancel: &CancellationToken,
    ) -> AppResult<()> {
        let mut names = HashSet::new();
        let mut reported = std::time::Instant::now();
        for item in &request.items {
            if cancel.is_cancelled() {
                return Ok(());
            }
            let label = item.asset.to_string();
            match self.export_photo(export, dir, request, item, &mut names).await {
                Ok(Ok(files)) => {
                    progress.added += 1;
                    export.assets += 1;
                    export.files += files;
                }
                Ok(Err(reason)) => {
                    progress.warning_count += 1;
                    self.inner
                        .catalog
                        .add_job_issue(export.job_id, IssueSeverity::Warning, &label, &reason)
                        .await?;
                }
                Err(err) => return Err(err),
            }
            progress.processed += 1;
            if reported.elapsed() >= std::time::Duration::from_millis(500) {
                reported = std::time::Instant::now();
                self.inner.catalog.update_job_progress(export.job_id, progress).await?;
                self.publish_job(export.job_id).await;
            }
        }
        // Sizes read back from disk, every file flushed.
        let sums = self.inner.storage.export_checksums(dir).await?;
        export.bytes = sums.iter().map(|s| s.size).sum();
        Ok(())
    }

    /// Renders one photo; `Ok(Err(reason))` when it is skipped.
    async fn export_photo(
        &self,
        export: &Export,
        dir: &Path,
        request: &PhotoExportRequest,
        item: &PhotoExportItem,
        names: &mut HashSet<String>,
    ) -> AppResult<Result<u64, String>> {
        let detail = match self.get_asset(item.asset).await {
            Ok(detail) if detail.library_id == export.library_id => detail,
            Ok(_) | Err(AppError::NotFound(_)) => return Ok(Err("not a medium of this library".into())),
            Err(err) => return Err(err),
        };
        let name = &detail.summary.file_name;
        if detail.summary.kind == MediaKind::Video {
            return Ok(Err(format!("'{name}' is a video; videos are not exported as photos")));
        }
        let recipe = match self.export_recipe(item).await? {
            Ok(recipe) => recipe,
            Err(reason) => return Ok(Err(format!("'{name}': {reason}"))),
        };
        let Some(original) = self.readable(item.asset).await? else {
            return Ok(Err(format!("'{name}' has no reachable copy")));
        };
        let format = original.format;
        let source = match self.original_file(item.asset, &original).await {
            Ok(path) => path,
            Err(err) => return Ok(Err(format!("'{name}' cannot be read ({err})"))),
        };
        let file = unique_name(name, request.encoding.format.extension(), names);
        let output: PathBuf = dir.join(&file);
        let permit = self
            .inner
            .thumbnail_slots
            .clone()
            .acquire_owned()
            .await
            .map_err(AppError::internal)?;
        let rendered = self
            .inner
            .renderer
            .export_edit(&source, format, &recipe, &request.encoding, &output)
            .await;
        drop(permit);
        if let Err(err) = rendered {
            let _ = tokio::fs::remove_file(&output).await;
            return Ok(Err(format!("'{name}' could not be rendered ({err})")));
        }
        self.inner.storage.flush_export_file(dir, &file).await?;
        let mut files = 1;
        if request.sidecars {
            let sidecar = format!("{}.xmp", file.rsplit_once('.').map_or(file.as_str(), |(stem, _)| stem));
            let written = self
                .inner
                .storage
                .write_export_files(
                    dir,
                    vec![ExportWrite {
                        rel: sidecar.clone(),
                        bytes: photo_xmp(&detail, request.include_gps).into_bytes(),
                        append: false,
                    }],
                )
                .await?;
            if let Some(Some(reason)) = written.first() {
                return Ok(Err(format!("'{name}': the sidecar was not written ({reason})")));
            }
            self.inner.storage.flush_export_file(dir, &sidecar).await?;
            files += 1;
        }
        Ok(Ok(files))
    }

    /// The recipe to apply: the named variant's or the most recently changed
    /// one's, or the neutral recipe.
    async fn export_recipe(&self, item: &PhotoExportItem) -> AppResult<Result<EditRecipe, String>> {
        let variants = self.inner.catalog.edit_variants(item.asset).await?;
        let chosen = match item.variant {
            Some(id) => match variants.into_iter().find(|v| v.id == id) {
                Some(v) => Some(v),
                None => return Ok(Err("the chosen edit variant does not exist".into())),
            },
            None => variants.into_iter().max_by_key(|v| v.updated_at),
        };
        Ok(Ok(chosen.map(|v| v.recipe).unwrap_or_default()))
    }
}

/// `stem.ext`, made unique case-insensitively within the export (`stem-2.ext`, …).
fn unique_name(file_name: &str, extension: &str, taken: &mut HashSet<String>) -> String {
    let stem = file_name.rsplit_once('.').map_or(file_name, |(stem, _)| stem);
    let stem = safe_name(stem, "photo");
    let mut name = format!("{stem}.{extension}");
    let mut n = 2;
    // The sidecar shares the stem, so stems are what must differ.
    while !taken.insert(name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s).to_lowercase()) {
        name = format!("{stem}-{n}.{extension}");
        n += 1;
    }
    name
}

/// An XMP sidecar for an exported picture.
pub fn photo_xmp(detail: &AssetDetail, include_gps: bool) -> String {
    let s = &detail.summary;
    let mut out = String::new();
    out.push_str("<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n");
    let _ = writeln!(
        out,
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\" x:xmptk=\"imgstow {}\">",
        env!("CARGO_PKG_VERSION")
    );
    out.push_str(" <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n");
    out.push_str("  <rdf:Description rdf:about=\"\"\n");
    out.push_str("    xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"\n");
    out.push_str("    xmlns:dc=\"http://purl.org/dc/elements/1.1/\"\n");
    out.push_str("    xmlns:exif=\"http://ns.adobe.com/exif/1.0/\"\n");
    out.push_str("    xmlns:photoshop=\"http://ns.adobe.com/photoshop/1.0/\"\n");
    out.push_str("    xmlns:lr=\"http://ns.adobe.com/lightroom/1.0/\"");
    let _ = write!(out, "\n    xmp:Rating=\"{}\"", s.rating);
    if matches!(
        s.capture_source,
        CaptureTimeSource::ExifOriginal | CaptureTimeSource::ExifDigitized | CaptureTimeSource::ContainerCreation
    ) {
        let date = format!("{}{}", s.capture_local, s.capture_offset.as_deref().unwrap_or(""));
        let _ = write!(
            out,
            "\n    exif:DateTimeOriginal=\"{0}\"\n    photoshop:DateCreated=\"{0}\"",
            xml_escape(&date)
        );
    }
    if include_gps && let (Some(lat), Some(lon)) = (detail.gps_latitude, detail.gps_longitude) {
        let _ = write!(
            out,
            "\n    exif:GPSLatitude=\"{}\"\n    exif:GPSLongitude=\"{}\"",
            gps_coordinate(lat, 'N', 'S'),
            gps_coordinate(lon, 'E', 'W')
        );
    }
    out.push_str(">\n");
    let lang_alt = |out: &mut String, property: &str, value: &Option<String>| {
        if let Some(v) = value.as_deref().filter(|v| !v.is_empty()) {
            let _ = writeln!(
                out,
                "   <{property}>\n    <rdf:Alt>\n     <rdf:li xml:lang=\"x-default\">{}</rdf:li>\n    </rdf:Alt>\n   </{property}>",
                xml_escape(v)
            );
        }
    };
    lang_alt(&mut out, "dc:title", &detail.title);
    lang_alt(&mut out, "dc:description", &detail.description);
    lang_alt(&mut out, "dc:rights", &detail.copyright);
    if let Some(creator) = detail.creator.as_deref().filter(|v| !v.is_empty()) {
        let _ = writeln!(
            out,
            "   <dc:creator>\n    <rdf:Seq>\n     <rdf:li>{}</rdf:li>\n    </rdf:Seq>\n   </dc:creator>",
            xml_escape(creator)
        );
    }
    // Keywords: the file's own and the leaf of every tag; tag paths hierarchically.
    let mut keywords: Vec<&str> = detail.keywords.iter().map(String::as_str).collect();
    keywords.extend(detail.tags.iter().filter_map(|t| t.rsplit('/').next()));
    keywords.sort_unstable();
    keywords.dedup();
    let bag = |out: &mut String, property: &str, values: &[&str]| {
        if values.is_empty() {
            return;
        }
        let _ = writeln!(out, "   <{property}>\n    <rdf:Bag>");
        for v in values {
            let _ = writeln!(out, "     <rdf:li>{}</rdf:li>", xml_escape(v));
        }
        let _ = writeln!(out, "    </rdf:Bag>\n   </{property}>");
    };
    bag(&mut out, "dc:subject", &keywords);
    let hierarchy: Vec<String> = detail.tags.iter().map(|t| t.replace('/', "|")).collect();
    let hierarchy: Vec<&str> = hierarchy.iter().map(String::as_str).collect();
    bag(&mut out, "lr:hierarchicalSubject", &hierarchy);
    out.push_str("  </rdf:Description>\n </rdf:RDF>\n</x:xmpmeta>\n<?xpacket end=\"w\"?>\n");
    out
}

/// XMP GPS coordinate: degrees and decimal minutes with a hemisphere letter.
fn gps_coordinate(value: f64, positive: char, negative: char) -> String {
    let hemisphere = if value < 0.0 { negative } else { positive };
    let value = value.abs();
    let degrees = value.trunc();
    let minutes = (value - degrees) * 60.0;
    format!("{},{:.6}{}", degrees as u32, minutes, hemisphere)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_per_stem_case_insensitively() {
        let mut taken = HashSet::new();
        assert_eq!(unique_name("IMG_1.CR3", "jpg", &mut taken), "IMG_1.jpg");
        assert_eq!(unique_name("img_1.jpeg", "jpg", &mut taken), "img_1-2.jpg");
        assert_eq!(unique_name("IMG_1.png", "jpg", &mut taken), "IMG_1-3.jpg");
        assert_eq!(unique_name("a:b.png", "tif", &mut taken), "a_b.tif");
        assert_eq!(unique_name(".hidden", "png", &mut taken), "photo.png");
    }

    #[test]
    fn gps_coordinates_use_degrees_and_minutes() {
        assert_eq!(gps_coordinate(47.5, 'N', 'S'), "47,30.000000N");
        assert_eq!(gps_coordinate(-8.25, 'E', 'W'), "8,15.000000W");
    }

    #[test]
    fn requests_are_checked() {
        let request = |format, quality, max_edge, sixteen_bit, include_gps| PhotoExportRequest {
            parent: "/tmp".into(),
            items: vec![PhotoExportItem {
                asset: AssetId::new(),
                variant: None,
            }],
            encoding: PhotoEncoding {
                format,
                quality,
                max_edge,
                sixteen_bit,
            },
            sidecars: false,
            include_gps,
        };
        assert!(request(PhotoFormat::Jpeg, 90, Some(2048), false, false).check().is_ok());
        assert!(request(PhotoFormat::Tiff, 90, None, true, false).check().is_ok());
        assert!(request(PhotoFormat::Jpeg, 0, None, false, false).check().is_err());
        assert!(request(PhotoFormat::Jpeg, 90, Some(8), false, false).check().is_err());
        assert!(request(PhotoFormat::Webp, 90, None, true, false).check().is_err());
        assert!(request(PhotoFormat::Png, 90, None, false, true).check().is_err());
        let mut empty = request(PhotoFormat::Png, 90, None, false, false);
        empty.items.clear();
        assert!(empty.check().is_err());
    }
}

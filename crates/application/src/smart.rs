//! Smart albums (LIB-03.2): saved, parameterized rules over the catalog. A rule
//! is a fixed set of typed criteria, never free SQL; the catalog adapter turns
//! it into bound query parameters.

use crate::error::{AppError, AppResult};
use crate::model::{KindFilter, TimelineFilter};
use crate::service::App;
use imgstow_domain::{AlbumName, Flag, LibraryId, MediaFormat, SmartAlbumId, StorageRootId, TagPath};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashSet;
use time::OffsetDateTime;
use utoipa::ToSchema;

/// Most values in one list of a rule (cameras, lenses, formats, tags, roots).
pub const MAX_RULE_VALUES: usize = 50;
/// Most characters of an import source (a folder path).
pub const MAX_IMPORT_SOURCE_CHARS: usize = 4096;
/// Most characters of a camera or lens value.
pub const MAX_RULE_VALUE_CHARS: usize = 200;

/// Whether a medium has a capture location (GPS coordinates).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LocationRule {
    Known,
    Unknown,
}

/// Whether an original can be read now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OnlineRule {
    /// At least one present copy on a storage root that is not offline, or
    /// an offline copy (ADR 0050).
    Online,
    /// Neither: every copy is on an offline root or missing.
    Offline,
}

/// The rule of a smart album. Every criterion that is set must hold; a list
/// matches any of its values, except `tags`, which must all be present (each
/// including the tags below it). Absent fields and empty lists do not restrict.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SmartRule {
    pub kind: Option<KindFilter>,
    /// File formats, any of.
    pub formats: Vec<MediaFormat>,
    /// First local capture day `YYYY-MM-DD`, inclusive.
    pub captured_from: Option<String>,
    /// Last local capture day `YYYY-MM-DD`, inclusive.
    pub captured_to: Option<String>,
    /// Camera models as reported by the camera, any of.
    pub cameras: Vec<String>,
    /// Lens models, any of.
    pub lenses: Vec<String>,
    pub location: Option<LocationRule>,
    /// At least this many stars (1 to 5).
    pub min_rating: Option<u8>,
    /// Only favourites.
    pub favorite: bool,
    pub flag: Option<Flag>,
    /// Tag paths, all of.
    pub tags: Vec<String>,
    pub availability: Option<OnlineRule>,
    /// Edited (an edit variant changes the picture) or never edited.
    pub edited: Option<bool>,
    /// Storage roots (sources) holding a present copy, any of.
    pub storage_roots: Vec<StorageRootId>,
    /// Import sources, any of: media copied into a managed folder by an import
    /// from this source folder (as the import recorded it; see the facets).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub import_sources: Vec<String>,
}

impl SmartRule {
    /// True when no criterion is set (the rule would match every medium).
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Validates the rule and returns its canonical form: values trimmed,
    /// duplicates removed, tags in their canonical spelling. Errors name the
    /// offending criterion.
    pub fn normalized(mut self) -> Result<Self, String> {
        if self.is_empty() {
            return Err("a smart album needs at least one criterion".into());
        }
        for (name, day) in [
            ("captured_from", &self.captured_from),
            ("captured_to", &self.captured_to),
        ] {
            if let Some(day) = day
                && day.parse::<jiff::civil::Date>().is_err()
            {
                return Err(format!("{name} must be a date YYYY-MM-DD"));
            }
            if day.as_ref().is_some_and(|d| d.len() != 10) {
                return Err(format!("{name} must be a date YYYY-MM-DD"));
            }
        }
        if let (Some(from), Some(to)) = (&self.captured_from, &self.captured_to)
            && from > to
        {
            return Err("captured_from must not be after captured_to".into());
        }
        if self
            .min_rating
            .is_some_and(|r| r == 0 || r > imgstow_domain::MAX_RATING)
        {
            return Err("min_rating must be 1 to 5".into());
        }
        self.cameras = texts("cameras", self.cameras)?;
        self.lenses = texts("lenses", self.lenses)?;
        let mut formats = HashSet::new();
        self.formats.retain(|f| formats.insert(*f));
        limit("formats", self.formats.len())?;
        let mut roots = HashSet::new();
        self.storage_roots.retain(|r| roots.insert(*r));
        limit("storage_roots", self.storage_roots.len())?;
        let mut sources = HashSet::new();
        for source in &self.import_sources {
            let chars = source.chars().count();
            if chars == 0 || chars > MAX_IMPORT_SOURCE_CHARS || source.chars().any(char::is_control) {
                return Err(format!(
                    "import_sources: values must have 1 to {MAX_IMPORT_SOURCE_CHARS} characters"
                ));
            }
        }
        // Paths are compared exactly as recorded (no trimming).
        self.import_sources.retain(|s| sources.insert(s.clone()));
        limit("import_sources", self.import_sources.len())?;
        let mut keys = HashSet::new();
        let mut tags = Vec::with_capacity(self.tags.len());
        for tag in &self.tags {
            let tag = TagPath::new(tag).map_err(|e| format!("tags: {e}"))?;
            if keys.insert(tag.key()) {
                tags.push(tag.as_str().to_owned());
            }
        }
        limit("tags", tags.len())?;
        self.tags = tags;
        Ok(self)
    }
}

fn limit(name: &str, len: usize) -> Result<(), String> {
    if len > MAX_RULE_VALUES {
        return Err(format!("{name} may hold at most {MAX_RULE_VALUES} values"));
    }
    Ok(())
}

/// Trims, drops duplicates and checks the length of camera or lens values.
/// Values are compared exactly: they come from the facet list.
fn texts(name: &str, values: Vec<String>) -> Result<Vec<String>, String> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(values.len());
    for value in values {
        let value = value.trim().to_owned();
        let chars = value.chars().count();
        if chars == 0 || chars > MAX_RULE_VALUE_CHARS || value.chars().any(char::is_control) {
            return Err(format!(
                "{name}: values must have 1 to {MAX_RULE_VALUE_CHARS} characters"
            ));
        }
        if seen.insert(value.clone()) {
            out.push(value);
        }
    }
    limit(name, out.len())?;
    Ok(out)
}

/// A smart album: a named rule whose media are found anew on every view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SmartAlbum {
    pub id: SmartAlbumId,
    pub library_id: LibraryId,
    pub name: String,
    pub rule: SmartRule,
    /// Incremented by every change; sent back with changes (CAT-06).
    pub revision: u64,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: OffsetDateTime,
}

/// Rename and/or new rule of a smart album, based on the revision the client saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmartAlbumUpdate {
    pub revision: u64,
    pub name: Option<AlbumName>,
    pub rule: Option<SmartRule>,
}

/// A camera model with its make and the number of media taken with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct CameraCount {
    pub make: Option<String>,
    pub model: String,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ValueCount {
    pub value: String,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct FormatCount {
    pub format: MediaFormat,
    pub count: u64,
}

/// Values present in a library, for choosing rule criteria. Each list is sorted
/// by frequency and holds at most [`MAX_FACET_VALUES`] entries.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct Facets {
    pub cameras: Vec<CameraCount>,
    pub lenses: Vec<ValueCount>,
    pub formats: Vec<FormatCount>,
    /// Source folders of imports with the media they brought (most recent first).
    pub import_sources: Vec<ImportSourceCount>,
}

/// A source folder of imports into this library and the media copied from it
/// that are still in the library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ImportSourceCount {
    pub source: String,
    pub count: u64,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub last_imported_at: OffsetDateTime,
}

/// Most values per facet list.
pub const MAX_FACET_VALUES: u32 = 500;

/// Number of media a rule currently matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct RuleMatch {
    pub count: u64,
}

impl App {
    pub async fn list_smart_albums(&self, library: LibraryId) -> AppResult<Vec<SmartAlbum>> {
        self.require_library(library).await?;
        self.inner.catalog.list_smart_albums(library).await
    }

    pub(crate) async fn require_smart_album(&self, id: SmartAlbumId) -> AppResult<SmartAlbum> {
        self.inner
            .catalog
            .get_smart_album(id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("smart album {id}")))
    }

    /// Validates a rule for `library`, including that its storage roots belong to it.
    async fn check_rule(&self, library: LibraryId, rule: SmartRule) -> AppResult<SmartRule> {
        let rule = rule.normalized().map_err(AppError::InvalidInput)?;
        for root in &rule.storage_roots {
            match self.inner.catalog.get_storage_root(*root).await? {
                Some(r) if r.library_id == library => {}
                _ => return Err(AppError::NotFound(format!("storage root {root} in this library"))),
            }
        }
        Ok(rule)
    }

    pub async fn create_smart_album(&self, library: LibraryId, name: &str, rule: SmartRule) -> AppResult<SmartAlbum> {
        self.require_library(library).await?;
        let name = Self::album_name(name)?;
        let rule = self.check_rule(library, rule).await?;
        let id = self.inner.catalog.insert_smart_album(library, &name, &rule).await?;
        self.inner
            .catalog
            .append_audit("smart_albums.create", &id.to_string(), json!({}))
            .await?;
        self.publish_albums(library);
        self.require_smart_album(id).await
    }

    /// Renames a smart album and/or replaces its rule.
    pub async fn update_smart_album(
        &self,
        id: SmartAlbumId,
        revision: u64,
        name: Option<&str>,
        rule: Option<SmartRule>,
    ) -> AppResult<SmartAlbum> {
        let album = self.require_smart_album(id).await?;
        if name.is_none() && rule.is_none() {
            return Err(AppError::InvalidInput("nothing to change".into()));
        }
        let rule = match rule {
            Some(rule) => Some(self.check_rule(album.library_id, rule).await?),
            None => None,
        };
        let update = SmartAlbumUpdate {
            revision,
            name: name.map(Self::album_name).transpose()?,
            rule,
        };
        self.inner.catalog.update_smart_album(id, &update).await?;
        self.inner
            .catalog
            .append_audit(
                "smart_albums.update",
                &id.to_string(),
                json!({ "renamed": update.name.is_some(), "rule": update.rule.is_some() }),
            )
            .await?;
        self.publish_albums(album.library_id);
        self.require_smart_album(id).await
    }

    /// Deletes a smart album. Media are never affected.
    pub async fn delete_smart_album(&self, id: SmartAlbumId, revision: u64) -> AppResult<()> {
        let album = self.require_smart_album(id).await?;
        self.inner.catalog.delete_smart_album(id, revision).await?;
        self.inner
            .catalog
            .append_audit("smart_albums.delete", &id.to_string(), json!({}))
            .await?;
        self.publish_albums(album.library_id);
        Ok(())
    }

    /// How many media a rule matches now (for a live preview while editing).
    pub async fn preview_rule(
        &self,
        library: LibraryId,
        rule: SmartRule,
        marks_of: Option<imgstow_domain::UserId>,
    ) -> AppResult<RuleMatch> {
        let timeline = self
            .timeline(
                library,
                TimelineFilter {
                    rule: Some(rule),
                    marks_of,
                    ..TimelineFilter::default()
                },
            )
            .await?;
        Ok(RuleMatch { count: timeline.total })
    }

    /// Cameras, lenses and formats present in a library.
    pub async fn facets(&self, library: LibraryId) -> AppResult<Facets> {
        self.require_library(library).await?;
        self.inner.catalog.facets(library, MAX_FACET_VALUES).await
    }

    /// Resolves `smart_album` of a timeline filter into its rule, or checks a
    /// rule given directly.
    pub(crate) async fn resolve_rule(&self, library: LibraryId, filter: &mut TimelineFilter) -> AppResult<()> {
        if let Some(id) = filter.smart_album {
            let album = self.require_smart_album(id).await?;
            if album.library_id != library {
                return Err(AppError::NotFound(format!("smart album {id} in this library")));
            }
            filter.rule = Some(album.rule);
        } else if let Some(rule) = filter.rule.take() {
            filter.rule = Some(self.check_rule(library, rule).await?);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_are_normalized_and_checked() {
        let rule = SmartRule {
            cameras: vec![" X100V ".into(), "X100V".into()],
            formats: vec![MediaFormat::Jpeg, MediaFormat::Jpeg],
            tags: vec!["Reisen / Italien".into(), "reisen/italien".into()],
            captured_from: Some("2024-01-01".into()),
            captured_to: Some("2024-12-31".into()),
            ..SmartRule::default()
        }
        .normalized()
        .unwrap();
        assert_eq!(rule.cameras, ["X100V"]);
        assert_eq!(rule.formats, [MediaFormat::Jpeg]);
        assert_eq!(rule.tags.len(), 1);

        assert!(SmartRule::default().normalized().is_err());
        let bad = [
            SmartRule {
                captured_from: Some("2024-02-30".into()),
                ..SmartRule::default()
            },
            SmartRule {
                captured_from: Some("2024-3-01".into()),
                ..SmartRule::default()
            },
            SmartRule {
                captured_from: Some("2024-05-02".into()),
                captured_to: Some("2024-05-01".into()),
                ..SmartRule::default()
            },
            SmartRule {
                min_rating: Some(0),
                ..SmartRule::default()
            },
            SmartRule {
                lenses: vec!["  ".into()],
                ..SmartRule::default()
            },
            SmartRule {
                tags: vec!["a//b".into()],
                ..SmartRule::default()
            },
            SmartRule {
                cameras: (0..=MAX_RULE_VALUES).map(|i| format!("c{i}")).collect(),
                ..SmartRule::default()
            },
        ];
        for rule in bad {
            assert!(rule.clone().normalized().is_err(), "{rule:?}");
        }
    }

    #[test]
    fn rules_reject_unknown_criteria() {
        assert!(serde_json::from_str::<SmartRule>(r#"{"sql":"1=1"}"#).is_err());
        let rule: SmartRule = serde_json::from_str(r#"{"favorite":true}"#).unwrap();
        assert!(rule.favorite);
    }
}

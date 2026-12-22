//! Applying an imgstow export to a library (LIB-04.4 roundtrip; ADR 0022).
//!
//! An export (`docs/formats/export-v1.md`) is read and checked against its
//! manifest, its media are matched to the library by content checksum (never by
//! name), and the organisation is planned: ratings, favourites and flags, tags,
//! albums with their folders and members, and smart albums. A preview shows the
//! plan; applying runs it as a job. Nothing is removed: tags, album items,
//! albums and smart albums are only added, and the trash is not applied.
//!
//! Two modes decide about marks (rating, favourite, flag): `fill` sets them only
//! where the library has none and reports disagreements; `export_wins` replaces
//! them with the export's values.

use crate::error::{AppError, AppResult};
use crate::export::{
    EXPORT_FORMAT, EXPORT_FORMAT_VERSION, ExportAlbumRecord, ExportAssetRecord, ExportEditRecord, ExportManifest,
};
use crate::model::{
    Album, AlbumKind, AssetChanges, AssetVersion, IssueSeverity, Job, JobKind, JobProgress, OrganisationSnapshot,
    StorageRoot,
};
use crate::service::{App, MAX_BATCH_ITEMS, MAX_BATCH_TAGS};
use crate::smart::{SmartAlbum, SmartRule};
use imgstow_domain::{
    AlbumId, AlbumName, AssetId, EditRecipe, EditVariantId, Flag, JobId, JobStatus, LibraryId, StorageRootId, TagPath,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, HashMap, HashSet};
use time::OffsetDateTime;
use tokio_util::sync::CancellationToken;
use utoipa::ToSchema;

/// Size limits of the files read from an export.
const MAX_MANIFEST_BYTES: u64 = 256 << 20;
const MAX_ASSETS_BYTES: u64 = 2 << 30;
const MAX_ALBUMS_BYTES: u64 = 64 << 20;
/// Problems listed one by one; the rest are counted in the job message.
const MAX_ISSUES: usize = 500;

/// How the export's rating, favourite and flag meet the library's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ApplyMode {
    /// Only where the library has no value; disagreements keep the library's.
    #[default]
    Fill,
    /// The export's values replace the library's.
    ExportWins,
}

/// What applying an export does (preview) or did (job message).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ApplyExportSummary {
    /// SHA-256 of `manifest.json`; send it back to apply exactly this export.
    pub manifest_sha256: String,
    /// Name of the exported library.
    pub library_name: String,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub exported_at: OffsetDateTime,
    pub mode: ApplyMode,
    /// Media in the export.
    pub records: u64,
    /// Media found in this library by content checksum.
    pub matched: u64,
    /// Media of the export that are not in this library.
    pub unmatched: u64,
    /// Media that match several media of this library, or several records the
    /// same medium; left out.
    pub ambiguous: u64,
    /// Media whose rating, favourite or flag change.
    pub marks_changed: u64,
    /// Media where library and export disagree and the library's marks stay.
    pub marks_kept: u64,
    /// Tag assignments added.
    pub tags_added: u64,
    pub albums_created: u64,
    pub albums_existing: u64,
    pub albums_skipped: u64,
    /// Media added to albums (new ones follow the export's album order).
    pub album_items_added: u64,
    /// Album covers chosen from the export.
    pub covers_set: u64,
    pub smart_albums_created: u64,
    pub smart_albums_existing: u64,
    pub smart_albums_skipped: u64,
    /// Media in the export's trash; the trash is not applied.
    pub trashed_ignored: u64,
    /// Edited variants created, or set where the library's variant of the
    /// same name is unedited (or, with `export_wins`, differs).
    pub edits_added: u64,
    /// Variants of the same name edited differently in the library, kept.
    pub edits_kept: u64,
}

/// One entry of `smart_albums.json` (the id is not needed).
#[derive(Debug, Clone, Deserialize)]
struct SmartAlbumRecord {
    name: String,
    rule: SmartRule,
}

/// An export read from disk and checked against its manifest.
#[derive(Debug, Clone)]
pub struct LoadedExport {
    pub manifest: ExportManifest,
    pub manifest_sha256: String,
    pub assets: Vec<ExportAssetRecord>,
    pub albums: Vec<ExportAlbumRecord>,
    smart_albums: Vec<SmartAlbumRecord>,
}

impl LoadedExport {
    /// Parses and checks the files of an export: `files` holds the manifest
    /// (with its SHA-256) and every other file with the SHA-256 of its bytes.
    fn parse(manifest: (&[u8], &str), files: &[(&str, &[u8], &str)]) -> AppResult<Self> {
        let parsed: ExportManifest = serde_json::from_slice(manifest.0)
            .map_err(|e| AppError::InvalidInput(format!("manifest.json is not an imgstow export manifest ({e})")))?;
        if parsed.format != EXPORT_FORMAT {
            return Err(AppError::InvalidInput(
                "this folder does not hold an imgstow export".into(),
            ));
        }
        if parsed.format_version > EXPORT_FORMAT_VERSION {
            return Err(AppError::Unsupported(format!(
                "the export has format version {}, newer than this imgstow reads ({EXPORT_FORMAT_VERSION}); update imgstow",
                parsed.format_version
            )));
        }
        if parsed.kind != "metadata" && parsed.kind != "full" {
            return Err(AppError::Unsupported(format!(
                "exports of kind '{}' cannot be applied",
                parsed.kind
            )));
        }
        for (name, bytes, sha256) in files {
            let listed = parsed.files.iter().find(|f| f.path == *name).ok_or_else(|| {
                AppError::InvalidInput(format!(
                    "{name} is not listed in the manifest; the export is incomplete"
                ))
            })?;
            if listed.size != bytes.len() as u64 || listed.sha256 != *sha256 {
                return Err(AppError::InvalidInput(format!(
                    "{name} does not match its checksum in the manifest; the export was changed or is damaged"
                )));
            }
        }
        let file = |name: &str| {
            files
                .iter()
                .find(|(n, _, _)| *n == name)
                .map(|(_, b, _)| *b)
                .unwrap_or_default()
        };
        let text = std::str::from_utf8(file("assets.jsonl"))
            .map_err(|_| AppError::InvalidInput("assets.jsonl is not UTF-8".into()))?;
        let mut assets = Vec::new();
        for (n, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            assets
                .push(serde_json::from_str(line).map_err(|e| {
                    AppError::InvalidInput(format!("assets.jsonl line {} cannot be read ({e})", n + 1))
                })?);
        }
        let albums = serde_json::from_slice(file("albums.json"))
            .map_err(|e| AppError::InvalidInput(format!("albums.json cannot be read ({e})")))?;
        let smart_albums = serde_json::from_slice(file("smart_albums.json"))
            .map_err(|e| AppError::InvalidInput(format!("smart_albums.json cannot be read ({e})")))?;
        Ok(Self {
            manifest: parsed,
            manifest_sha256: manifest.1.to_owned(),
            assets,
            albums,
            smart_albums,
        })
    }
}

/// Where an album of the export ends up in the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AlbumTarget {
    Existing(AlbumId),
    /// Created by the plan step with this index.
    New(usize),
    Skipped,
}

#[derive(Debug, Clone)]
struct AlbumStep {
    parent: Option<AlbumTarget>,
    kind: AlbumKind,
    name: AlbumName,
    /// Path in the export, for messages.
    path: String,
}

/// Everything applying an export would do, computed without writing.
#[derive(Debug, Clone)]
struct Plan {
    summary: ApplyExportSummary,
    changes: Vec<(AssetVersion, AssetChanges)>,
    /// Albums to create, parents before children.
    albums: Vec<AlbumStep>,
    /// Media to add per album (existing or created), in the export's order.
    items: Vec<(AlbumTarget, String, Vec<AssetId>)>,
    /// Covers to choose per album.
    covers: Vec<(AlbumTarget, String, AssetId)>,
    smart: Vec<(AlbumName, SmartRule)>,
    /// Exported edits per matched medium, decided in [`App::plan_edits`].
    exported_edits: Vec<(AssetId, String, Vec<ExportEditRecord>)>,
    edits: Vec<EditStep>,
    issues: Vec<(IssueSeverity, String, String)>,
}

/// One edited variant to create or to set.
#[derive(Debug, Clone)]
struct EditStep {
    asset: AssetId,
    /// The medium, for messages.
    item: String,
    name: String,
    recipe: EditRecipe,
    /// The library's variant of the same name and its revision, if any.
    existing: Option<(EditVariantId, u64)>,
}

/// Names of a library's albums by parent, for matching by structure: the same
/// name (ignoring case, like the catalog) under the same parent.
fn album_children(albums: &[Album]) -> HashMap<(Option<AlbumId>, String), &Album> {
    albums
        .iter()
        .filter_map(|a| Some(((a.parent_id, AlbumName::new(&a.name).ok()?.key()), a)))
        .collect()
}

/// Maps the export's storage roots to the library's: same folder path, else a
/// unique display name.
fn map_roots(export: &ExportManifest, roots: &[StorageRoot]) -> HashMap<StorageRootId, StorageRootId> {
    let mut out = HashMap::new();
    for root in &export.roots {
        let by_location = roots.iter().find(|r| r.location == root.location);
        let by_name: Vec<&StorageRoot> = roots.iter().filter(|r| r.display_name == root.display_name).collect();
        if let Some(target) = by_location.or(if by_name.len() == 1 { Some(by_name[0]) } else { None }) {
            out.insert(root.id, target.id);
        }
    }
    out
}

fn plan(
    export: &LoadedExport,
    snapshot: &OrganisationSnapshot,
    albums: &[Album],
    smart: &[SmartAlbum],
    roots: &[StorageRoot],
    mode: ApplyMode,
) -> Plan {
    let mut summary = ApplyExportSummary {
        manifest_sha256: export.manifest_sha256.clone(),
        library_name: export.manifest.library.name.clone(),
        exported_at: export.manifest.created_at,
        mode,
        records: export.assets.len() as u64,
        matched: 0,
        unmatched: 0,
        ambiguous: 0,
        marks_changed: 0,
        marks_kept: 0,
        tags_added: 0,
        albums_created: 0,
        albums_existing: 0,
        albums_skipped: 0,
        album_items_added: 0,
        covers_set: 0,
        smart_albums_created: 0,
        smart_albums_existing: 0,
        smart_albums_skipped: 0,
        trashed_ignored: 0,
        edits_added: 0,
        edits_kept: 0,
    };
    let mut issues = Vec::new();
    let mut warn = |item: &str, message: String| issues.push((IssueSeverity::Warning, item.to_owned(), message));

    // Media: matched by the content of any of their files.
    let mut claimed: HashSet<AssetId> = HashSet::new();
    let mut members: HashMap<AlbumId, Vec<AssetId>> = HashMap::new();
    // Media of the export -> the matched media of this library.
    let mut local: HashMap<AssetId, AssetId> = HashMap::new();
    let mut changes = Vec::new();
    let mut exported_edits = Vec::new();
    for record in &export.assets {
        let name = record
            .locations
            .first()
            .map_or_else(|| record.id.to_string(), |l| l.relative_path.clone());
        let mut targets: Vec<AssetId> = record
            .locations
            .iter()
            .filter_map(|l| snapshot.content.get(&l.sha256))
            .flatten()
            .copied()
            .collect();
        targets.sort();
        targets.dedup();
        // Several media with this content (duplicates): the one with the
        // record's own id wins, as when an export goes back to its library.
        if targets.len() > 1 && targets.contains(&record.id) {
            targets = vec![record.id];
        }
        let target = match targets.as_slice() {
            [] => {
                summary.unmatched += 1;
                warn(&name, "not in this library (no file with the same content)".into());
                continue;
            }
            [one] if !claimed.contains(one) => *one,
            [_] => {
                summary.ambiguous += 1;
                warn(
                    &name,
                    "another medium of the export has the same content; left out".into(),
                );
                continue;
            }
            _ => {
                summary.ambiguous += 1;
                warn(
                    &name,
                    "its content belongs to several media of this library; left out".into(),
                );
                continue;
            }
        };
        let Some(current) = snapshot.assets.get(&target).copied() else {
            summary.unmatched += 1;
            continue;
        };
        claimed.insert(target);
        summary.matched += 1;
        if record.trashed_at.is_some() {
            summary.trashed_ignored += 1;
        }

        let mut change = AssetChanges::default();
        let mut kept = false;
        match mode {
            ApplyMode::Fill => {
                if record.rating > 0 && current.rating == 0 {
                    change.rating = Some(record.rating);
                } else if record.rating > 0 && record.rating != current.rating {
                    kept = true;
                }
                if record.favorite && !current.favorite {
                    change.favorite = Some(true);
                }
                if record.flag != Flag::None && current.flag == Flag::None {
                    change.flag = Some(record.flag);
                } else if record.flag != Flag::None && record.flag != current.flag {
                    kept = true;
                }
            }
            ApplyMode::ExportWins => {
                if record.rating != current.rating {
                    change.rating = Some(record.rating);
                }
                if record.favorite != current.favorite {
                    change.favorite = Some(record.favorite);
                }
                if record.flag != current.flag {
                    change.flag = Some(record.flag);
                }
            }
        }
        if kept {
            summary.marks_kept += 1;
            warn(&name, "rating or flag differ; the library's are kept".into());
        }
        let marks_change = change.rating.is_some() || change.favorite.is_some() || change.flag.is_some();
        if marks_change {
            summary.marks_changed += 1;
        }
        let have: HashSet<String> = snapshot
            .tags
            .get(&target)
            .into_iter()
            .flatten()
            .filter_map(|t| TagPath::new(t).ok().map(|t| t.key()))
            .collect();
        let mut seen = HashSet::new();
        for tag in &record.tags {
            match TagPath::new(tag) {
                Ok(path) if !have.contains(&path.key()) && seen.insert(path.key()) => change.add_tags.push(path),
                Ok(_) => {}
                Err(err) => warn(&name, format!("tag '{tag}' left out ({err})")),
            }
        }
        summary.tags_added += change.add_tags.len() as u64;
        if marks_change || !change.add_tags.is_empty() {
            changes.push((
                AssetVersion {
                    id: target,
                    revision: current.revision,
                },
                change,
            ));
        }
        local.insert(record.id, target);
        if !record.edits.is_empty() {
            exported_edits.push((target, name.clone(), record.edits.clone()));
        }
        for album in &record.albums {
            members.entry(*album).or_default().push(target);
        }
    }

    // Albums: parents first, matched by name under the same parent.
    let children = album_children(albums);
    let by_id: HashMap<AlbumId, &ExportAlbumRecord> = export.albums.iter().map(|a| (a.id, a)).collect();
    let depth = |record: &ExportAlbumRecord| -> Option<usize> {
        let mut depth = 0;
        let mut parent = record.parent_id;
        while let Some(p) = parent {
            depth += 1;
            if depth > 64 {
                return None; // a cycle
            }
            parent = by_id.get(&p)?.parent_id;
        }
        Some(depth)
    };
    let mut ordered: Vec<(usize, &ExportAlbumRecord)> = Vec::new();
    for record in &export.albums {
        match depth(record) {
            Some(d) => ordered.push((d, record)),
            None => warn(
                &record.path,
                "album folder structure is broken in the export; left out".into(),
            ),
        }
    }
    ordered.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.path.cmp(&b.1.path)));
    let mut targets: HashMap<AlbumId, AlbumTarget> = HashMap::new();
    let mut steps = Vec::new();
    for (_, record) in ordered {
        let parent = record
            .parent_id
            .map(|p| targets.get(&p).copied().unwrap_or(AlbumTarget::Skipped));
        if parent == Some(AlbumTarget::Skipped) {
            targets.insert(record.id, AlbumTarget::Skipped);
            summary.albums_skipped += 1;
            continue;
        }
        let name = match AlbumName::new(&record.name) {
            Ok(name) => name,
            Err(err) => {
                warn(&record.path, format!("album name not accepted ({err}); left out"));
                targets.insert(record.id, AlbumTarget::Skipped);
                summary.albums_skipped += 1;
                continue;
            }
        };
        let existing = match parent {
            None => children.get(&(None, name.key())),
            Some(AlbumTarget::Existing(id)) => children.get(&(Some(id), name.key())),
            _ => None,
        };
        let target = match existing {
            Some(album) if album.kind == record.kind => {
                summary.albums_existing += 1;
                AlbumTarget::Existing(album.id)
            }
            Some(_) => {
                warn(
                    &record.path,
                    "an album and an album folder have the same name here; left out".into(),
                );
                summary.albums_skipped += 1;
                AlbumTarget::Skipped
            }
            None => {
                steps.push(AlbumStep {
                    parent,
                    kind: record.kind,
                    name,
                    path: record.path.clone(),
                });
                summary.albums_created += 1;
                AlbumTarget::New(steps.len() - 1)
            }
        };
        targets.insert(record.id, target);
    }
    let mut items = Vec::new();
    let mut member_lists: Vec<(AlbumId, Vec<AssetId>)> = members.into_iter().collect();
    member_lists.sort_by_key(|(id, _)| *id);
    for (album, mut assets) in member_lists {
        let Some(record) = by_id.get(&album) else {
            continue;
        };
        let target = targets.get(&album).copied().unwrap_or(AlbumTarget::Skipped);
        if record.kind != AlbumKind::Album || target == AlbumTarget::Skipped {
            continue;
        }
        if let AlbumTarget::Existing(id) = target {
            assets.retain(|a| !snapshot.album_items.contains(&(id, *a)));
        }
        // New members are appended in the export's album order; media the
        // order does not list (older exports) follow by id.
        let rank: HashMap<AssetId, usize> = record
            .order
            .iter()
            .enumerate()
            .filter_map(|(i, id)| Some((*local.get(id)?, i)))
            .collect();
        assets.sort_by_key(|a| (rank.get(a).copied().unwrap_or(usize::MAX), *a));
        assets.dedup();
        if !assets.is_empty() {
            summary.album_items_added += assets.len() as u64;
            items.push((target, record.path.clone(), assets));
        }
    }

    // Covers: for new albums, for existing ones without a chosen cover, and
    // with "export wins" for every album whose cover differs. The cover must be
    // in the album once its media are added.
    let mut covers = Vec::new();
    let by_album: HashMap<AlbumId, &Album> = albums.iter().map(|a| (a.id, a)).collect();
    for record in &export.albums {
        let Some(cover) = record.cover_id.and_then(|c| local.get(&c).copied()) else {
            continue;
        };
        let target = targets.get(&record.id).copied().unwrap_or(AlbumTarget::Skipped);
        let wanted = match target {
            AlbumTarget::Skipped => false,
            AlbumTarget::New(_) => true,
            AlbumTarget::Existing(id) => by_album.get(&id).is_some_and(|a| match mode {
                ApplyMode::Fill => !a.cover_chosen,
                ApplyMode::ExportWins => !(a.cover_chosen && a.cover_id == Some(cover)),
            }),
        };
        if wanted && record.kind == AlbumKind::Album {
            summary.covers_set += 1;
            covers.push((target, record.path.clone(), cover));
        }
    }

    // Smart albums: by name; folders in rules are mapped to this library's.
    let existing: HashMap<String, &SmartAlbum> = smart
        .iter()
        .filter_map(|s| Some((AlbumName::new(&s.name).ok()?.key(), s)))
        .collect();
    let root_map = map_roots(&export.manifest, roots);
    let mut smart_steps = Vec::new();
    for record in &export.smart_albums {
        let Ok(name) = AlbumName::new(&record.name) else {
            warn(&record.name, "smart album name not accepted; left out".into());
            summary.smart_albums_skipped += 1;
            continue;
        };
        let mut rule = record.rule.clone();
        let mapped: Option<Vec<StorageRootId>> = rule.storage_roots.iter().map(|r| root_map.get(r).copied()).collect();
        let Some(mapped) = mapped else {
            warn(
                &record.name,
                "refers to a folder that this library does not have; left out".into(),
            );
            summary.smart_albums_skipped += 1;
            continue;
        };
        rule.storage_roots = mapped;
        let rule = match rule.normalized() {
            Ok(rule) => rule,
            Err(err) => {
                warn(&record.name, format!("rule not accepted ({err}); left out"));
                summary.smart_albums_skipped += 1;
                continue;
            }
        };
        match existing.get(&name.key()) {
            Some(current) if current.rule == rule => summary.smart_albums_existing += 1,
            Some(_) => {
                warn(
                    &record.name,
                    "a smart album with this name and another rule exists; left out".into(),
                );
                summary.smart_albums_skipped += 1;
            }
            None => {
                summary.smart_albums_created += 1;
                smart_steps.push((name, rule));
            }
        }
    }

    Plan {
        summary,
        changes,
        albums: steps,
        items,
        covers,
        smart: smart_steps,
        exported_edits,
        edits: Vec::new(),
        issues,
    }
}

/// Groups changes that are equal, so that one catalog call applies them to
/// many media at once.
type ChangeKey = (Option<u8>, Option<bool>, Option<&'static str>, Vec<String>);

fn group_changes(changes: Vec<(AssetVersion, AssetChanges)>) -> Vec<(AssetChanges, Vec<AssetVersion>)> {
    let mut groups: BTreeMap<ChangeKey, (AssetChanges, Vec<AssetVersion>)> = BTreeMap::new();
    for (version, change) in changes {
        let mut tags: Vec<String> = change.add_tags.iter().map(|t| t.as_str().to_owned()).collect();
        tags.sort();
        let key = (change.rating, change.favorite, change.flag.map(Flag::as_str), tags);
        groups
            .entry(key)
            .or_insert_with(|| (change, Vec::new()))
            .1
            .push(version);
    }
    groups.into_values().collect()
}

impl App {
    /// Reads an export folder and checks it against its manifest.
    pub(crate) async fn load_export(&self, folder: &str) -> AppResult<LoadedExport> {
        let dir = self.inner.storage.resolve_folder(folder).await?;
        self.check_folder_policy(&dir)?;
        let storage = &self.inner.storage;
        let (manifest, manifest_sha256) = storage
            .read_export_file(&dir, "manifest.json", MAX_MANIFEST_BYTES)
            .await
            .map_err(|err| match err {
                AppError::NotFound(_) => AppError::InvalidInput(
                    "this folder has no manifest.json; choose the folder of an imgstow export".into(),
                ),
                other => other,
            })?;
        let mut files = Vec::new();
        for (name, max) in [
            ("assets.jsonl", MAX_ASSETS_BYTES),
            ("albums.json", MAX_ALBUMS_BYTES),
            ("smart_albums.json", MAX_ALBUMS_BYTES),
        ] {
            let (bytes, sha256) = storage.read_export_file(&dir, name, max).await?;
            files.push((name, bytes, sha256));
        }
        tokio::task::spawn_blocking(move || {
            let borrowed: Vec<(&str, &[u8], &str)> =
                files.iter().map(|(n, b, s)| (*n, b.as_slice(), s.as_str())).collect();
            LoadedExport::parse((&manifest, &manifest_sha256), &borrowed)
        })
        .await
        .map_err(|e| AppError::Internal(format!("reading the export stopped ({e})")))?
    }

    async fn plan_export(&self, library: LibraryId, export: &LoadedExport, mode: ApplyMode) -> AppResult<Plan> {
        let catalog = &self.inner.catalog;
        let snapshot = catalog.organisation_snapshot(library).await?;
        let albums = catalog.list_albums(library).await?;
        let smart = catalog.list_smart_albums(library).await?;
        let roots = catalog.list_storage_roots(library).await?;
        let mut plan = plan(export, &snapshot, &albums, &smart, &roots, mode);
        self.plan_edits(&mut plan, mode).await?;
        Ok(plan)
    }

    /// Decides the exported edits against the variants the matched media
    /// have: a new name is created; a variant of the same name takes the
    /// export's recipe when it is unedited (or always with `export_wins`).
    async fn plan_edits(&self, plan: &mut Plan, mode: ApplyMode) -> AppResult<()> {
        for (asset, item, records) in std::mem::take(&mut plan.exported_edits) {
            let current = self.inner.catalog.edit_variants(asset).await?;
            for record in records {
                let recipe: EditRecipe = match serde_json::from_value(record.recipe.clone()) {
                    Ok(recipe) => recipe,
                    Err(err) => {
                        plan.issues.push((
                            IssueSeverity::Warning,
                            item.clone(),
                            format!(
                                "edit '{}' left out: this imgstow cannot read its recipe ({err})",
                                record.name
                            ),
                        ));
                        continue;
                    }
                };
                let same = current
                    .iter()
                    .find(|v| v.name.to_lowercase() == record.name.to_lowercase());
                let existing = match same {
                    None => None,
                    Some(v) if v.recipe == recipe => continue,
                    Some(v) if v.edited && mode == ApplyMode::Fill => {
                        plan.summary.edits_kept += 1;
                        plan.issues.push((
                            IssueSeverity::Warning,
                            item.clone(),
                            format!("edit '{}' differs; the library's is kept", record.name),
                        ));
                        continue;
                    }
                    Some(v) => Some((v.id, v.revision)),
                };
                plan.summary.edits_added += 1;
                plan.edits.push(EditStep {
                    asset,
                    item: item.clone(),
                    name: record.name,
                    recipe,
                    existing,
                });
            }
        }
        Ok(())
    }

    /// What applying the export in `folder` would change, without changing it.
    pub async fn preview_apply_export(
        &self,
        library: LibraryId,
        folder: &str,
        mode: ApplyMode,
    ) -> AppResult<ApplyExportSummary> {
        self.require_library(library).await?;
        let export = self.load_export(folder).await?;
        Ok(self.plan_export(library, &export, mode).await?.summary)
    }

    /// [`Self::start_apply_export`] for `actor`: an account that applies an
    /// export sees the restored stars and favourites, so its own marks of the
    /// media that get new ones are dropped (ADR 0056). Others keep theirs.
    pub async fn start_apply_export_as(
        &self,
        actor: crate::accounts::Actor,
        library: LibraryId,
        folder: &str,
        mode: ApplyMode,
        manifest_sha256: &str,
    ) -> AppResult<Job> {
        if let Ok(user) = actor.user() {
            self.require_library(library).await?;
            let export = self.load_export(folder).await?;
            if export.manifest_sha256 == manifest_sha256 {
                let plan = self.plan_export(library, &export, mode).await?;
                let marked: Vec<_> = plan
                    .changes
                    .iter()
                    .filter(|(_, c)| c.rating.is_some() || c.favorite.is_some())
                    .map(|(v, _)| v.id)
                    .collect();
                self.inner.catalog.clear_personal_marks(user, &marked).await?;
            }
        }
        self.start_apply_export(library, folder, mode, manifest_sha256).await
    }

    /// Applies the export in `folder` as a job. `manifest_sha256` must be the
    /// value of the preview, so that exactly the previewed export is applied.
    pub async fn start_apply_export(
        &self,
        library: LibraryId,
        folder: &str,
        mode: ApplyMode,
        manifest_sha256: &str,
    ) -> AppResult<Job> {
        self.require_library(library).await?;
        let export = self.load_export(folder).await?;
        if export.manifest_sha256 != manifest_sha256 {
            return Err(AppError::Conflict(
                "the export changed since the preview; preview it again".into(),
            ));
        }
        let running = self.inner.catalog.list_jobs(library, 50).await?;
        if running
            .iter()
            .any(|j| j.kind == JobKind::ApplyExport && !j.status.is_terminal())
        {
            return Err(AppError::Conflict(
                "an export is already being applied to this library".into(),
            ));
        }
        let now = OffsetDateTime::now_utc();
        let job = Job {
            id: JobId::new(),
            kind: JobKind::ApplyExport,
            library_id: library,
            storage_root_id: None,
            status: JobStatus::Running,
            discovered: export.assets.len() as u64,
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
        self.inner
            .catalog
            .append_audit(
                "export.apply.start",
                &library.to_string(),
                json!({ "job": job.id.to_string(), "manifest_sha256": manifest_sha256, "mode": mode }),
            )
            .await?;
        self.publish_job(job.id).await;
        let cancel = self.register_job(job.id)?;
        let app = self.clone();
        let id = job.id;
        tokio::spawn(async move {
            app.run_apply_export(library, id, export, mode, cancel).await;
            app.unregister_job(id);
        });
        Ok(job)
    }

    async fn run_apply_export(
        &self,
        library: LibraryId,
        job: JobId,
        export: LoadedExport,
        mode: ApplyMode,
        cancel: CancellationToken,
    ) {
        let mut progress = JobProgress {
            discovered: export.assets.len() as u64,
            ..JobProgress::default()
        };
        let result = self
            .apply_plan(library, job, &export, mode, &mut progress, &cancel)
            .await;
        let catalog = &self.inner.catalog;
        let (status, message) = match result {
            Ok(_) if cancel.is_cancelled() => (
                JobStatus::Cancelled,
                "cancelled; changes made so far are kept".to_owned(),
            ),
            Ok(summary) => {
                let status = if progress.error_count > 0 || progress.warning_count > 0 {
                    JobStatus::CompletedWithErrors
                } else {
                    JobStatus::Succeeded
                };
                let message = format!(
                    "{} of {} media found; {} with new marks, {} tags added; {} albums and {} smart albums created, {} media added to albums; {} edits taken over; {} not in this library",
                    summary.matched,
                    summary.records,
                    summary.marks_changed,
                    summary.tags_added,
                    summary.albums_created,
                    summary.smart_albums_created,
                    summary.album_items_added,
                    summary.edits_added,
                    summary.unmatched,
                );
                let _ = catalog
                    .append_audit(
                        "export.apply.finish",
                        &library.to_string(),
                        json!({ "job": job.to_string(), "summary": summary }),
                    )
                    .await;
                (status, message)
            }
            Err(err) => (JobStatus::Failed, format!("applying the export failed ({err})")),
        };
        let _ = catalog.finish_job(job, status, &progress, Some(&message)).await;
        self.publish_job(job).await;
        // Marks taken from the export go into sidecars next to managed files (ADR 0038).
        self.request_sidecar_sync();
    }

    async fn apply_plan(
        &self,
        library: LibraryId,
        job: JobId,
        export: &LoadedExport,
        mode: ApplyMode,
        progress: &mut JobProgress,
        cancel: &CancellationToken,
    ) -> AppResult<ApplyExportSummary> {
        let catalog = &self.inner.catalog;
        let plan = self.plan_export(library, export, mode).await?;
        let mut issues = plan.issues.into_iter();
        let mut issue_count = 0usize;
        let mut report = async |progress: &mut JobProgress, severity: IssueSeverity, item: &str, message: &str| {
            match severity {
                IssueSeverity::Error => progress.error_count += 1,
                IssueSeverity::Warning => progress.warning_count += 1,
            }
            issue_count += 1;
            if issue_count <= MAX_ISSUES {
                let _ = catalog.add_job_issue(job, severity, item, message).await;
            }
        };
        for (severity, item, message) in issues.by_ref() {
            report(progress, severity, &item, &message).await;
        }
        progress.missing = plan.summary.unmatched + plan.summary.ambiguous;
        progress.unchanged = plan.summary.matched - plan.changes.len() as u64;

        // 1. Albums, parents first.
        let mut created: Vec<Option<AlbumId>> = Vec::with_capacity(plan.albums.len());
        for step in &plan.albums {
            if cancel.is_cancelled() {
                return Ok(plan.summary);
            }
            let parent = match step.parent {
                None => Ok(None),
                Some(AlbumTarget::Existing(id)) => Ok(Some(id)),
                Some(AlbumTarget::New(i)) => created.get(i).copied().flatten().map(Some).ok_or(()),
                Some(AlbumTarget::Skipped) => Err(()),
            };
            let id = match parent {
                Ok(parent) => match catalog.insert_album(library, parent, step.kind, &step.name).await {
                    Ok(id) => Some(id),
                    Err(err) => {
                        report(
                            progress,
                            IssueSeverity::Error,
                            &step.path,
                            &format!("album not created ({err})"),
                        )
                        .await;
                        None
                    }
                },
                Err(()) => None,
            };
            if id.is_some() {
                progress.added += 1;
            }
            created.push(id);
        }

        // 2. Album members.
        for (target, path, assets) in &plan.items {
            let album = match target {
                AlbumTarget::Existing(id) => Some(*id),
                AlbumTarget::New(i) => created.get(*i).copied().flatten(),
                AlbumTarget::Skipped => None,
            };
            let Some(album) = album else {
                continue;
            };
            for chunk in assets.chunks(MAX_BATCH_ITEMS) {
                if cancel.is_cancelled() {
                    return Ok(plan.summary);
                }
                if let Err(err) = catalog.change_album_items(library, album, chunk, &[]).await {
                    report(
                        progress,
                        IssueSeverity::Error,
                        path,
                        &format!("media not added ({err})"),
                    )
                    .await;
                }
            }
        }

        // Covers, with the album's current revision.
        for (target, path, cover) in &plan.covers {
            let album = match target {
                AlbumTarget::Existing(id) => Some(*id),
                AlbumTarget::New(i) => created.get(*i).copied().flatten(),
                AlbumTarget::Skipped => None,
            };
            let Some(album) = album else {
                continue;
            };
            let result = match catalog.get_album(album).await? {
                Some(current) => {
                    let update = crate::model::AlbumUpdate {
                        revision: current.revision,
                        name: None,
                        parent: None,
                        cover: Some(Some(*cover)),
                    };
                    catalog.update_album(album, &update).await
                }
                None => Err(AppError::NotFound(format!("album {album}"))),
            };
            if let Err(err) = result {
                report(
                    progress,
                    IssueSeverity::Warning,
                    path,
                    &format!("cover not set ({err})"),
                )
                .await;
            }
        }

        // 3. Marks and tags, equal changes together.
        for (change, versions) in group_changes(plan.changes) {
            for chunk in versions.chunks(MAX_BATCH_ITEMS) {
                if cancel.is_cancelled() {
                    return Ok(plan.summary);
                }
                // More tags than one change may carry: marks with the first
                // tags, then the remaining tags with the new revisions.
                let mut items = chunk.to_vec();
                let mut tags = change.add_tags.chunks(MAX_BATCH_TAGS).peekable();
                let mut first = true;
                loop {
                    let step = AssetChanges {
                        rating: if first { change.rating } else { None },
                        favorite: if first { change.favorite } else { None },
                        flag: if first { change.flag } else { None },
                        add_tags: tags.next().map(<[TagPath]>::to_vec).unwrap_or_default(),
                        remove_tags: Vec::new(),
                    };
                    let result = catalog.update_assets(library, &items, &step).await?;
                    for conflict in &result.conflicts {
                        report(
                            progress,
                            IssueSeverity::Warning,
                            &conflict.id.to_string(),
                            "changed in the meantime; not applied",
                        )
                        .await;
                    }
                    for missing in &result.missing {
                        report(
                            progress,
                            IssueSeverity::Warning,
                            &missing.to_string(),
                            "no longer in the library",
                        )
                        .await;
                    }
                    first = false;
                    if tags.peek().is_none() {
                        progress.updated += result.updated.len() as u64;
                        break;
                    }
                    items = result.updated;
                    if items.is_empty() {
                        break;
                    }
                }
                progress.processed += chunk.len() as u64;
                let _ = catalog.update_job_progress(job, progress).await;
                self.publish_job(job).await;
            }
        }

        // 4. Edits, through the edit service: recipes are checked against
        // the medium and its thumbnails follow.
        for step in &plan.edits {
            if cancel.is_cancelled() {
                return Ok(plan.summary);
            }
            let result = match step.existing {
                Some((variant, revision)) => self.save_edit(variant, revision, &step.recipe).await.map(drop),
                None => self
                    .create_edit_variant(step.asset, &step.name, Some(&step.recipe))
                    .await
                    .map(drop),
            };
            match result {
                Ok(()) => progress.added += 1,
                Err(err) => {
                    report(
                        progress,
                        IssueSeverity::Error,
                        &step.item,
                        &format!("edit '{}' not taken over ({err})", step.name),
                    )
                    .await;
                }
            }
        }

        // 5. Smart albums.
        for (name, rule) in &plan.smart {
            if let Err(err) = catalog.insert_smart_album(library, name, rule).await {
                report(
                    progress,
                    IssueSeverity::Error,
                    name.as_str(),
                    &format!("smart album not created ({err})"),
                )
                .await;
            } else {
                progress.added += 1;
            }
        }
        progress.processed = progress.discovered;
        if issue_count > MAX_ISSUES {
            let _ = catalog
                .add_job_issue(
                    job,
                    IssueSeverity::Warning,
                    "…",
                    &format!("{} more problems are not listed", issue_count - MAX_ISSUES),
                )
                .await;
        }
        Ok(plan.summary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::{ExportCapture, ExportCounts, ExportLibrary, ExportLocationRecord};
    use crate::model::AssetMarks;
    use crate::ports::ExportFileSum;
    use imgstow_domain::{CaptureTimeSource, MediaFormat, MediaKind, Presence, SmartAlbumId};

    fn sha(n: u8) -> String {
        format!("{n:064x}")
    }

    fn record(n: u8, rating: u8, flag: Flag, tags: &[&str], albums: &[AlbumId]) -> ExportAssetRecord {
        ExportAssetRecord {
            id: AssetId::new(),
            kind: MediaKind::Image,
            format: MediaFormat::Jpeg,
            capture: ExportCapture {
                local: "2024-01-01T00:00:00".into(),
                offset: None,
                source: CaptureTimeSource::Cataloged,
            },
            width: None,
            height: None,
            orientation: None,
            duration_ms: None,
            camera_make: None,
            camera_model: None,
            lens_model: None,
            gps_latitude: None,
            gps_longitude: None,
            video_codec: None,
            audio_codec: None,
            rating,
            favorite: false,
            flag,
            tags: tags.iter().map(|t| (*t).to_owned()).collect(),
            albums: albums.to_vec(),
            trashed_at: None,
            revision: 1,
            locations: vec![ExportLocationRecord {
                root_id: StorageRootId::new(),
                relative_path: format!("img{n}.jpg"),
                size_bytes: 1,
                sha256: sha(n),
                presence: Presence::Present,
                sidecar: None,
                original: None,
            }],
            edits: Vec::new(),
        }
    }

    fn export(assets: Vec<ExportAssetRecord>, albums: Vec<ExportAlbumRecord>) -> LoadedExport {
        LoadedExport {
            manifest: ExportManifest {
                format: EXPORT_FORMAT.into(),
                format_version: 1,
                kind: "metadata".into(),
                generator: "test".into(),
                created_at: OffsetDateTime::UNIX_EPOCH,
                library: ExportLibrary {
                    id: LibraryId::new(),
                    name: "Old".into(),
                },
                include_trashed: false,
                counts: ExportCounts::default(),
                roots: Vec::new(),
                files: Vec::new(),
            },
            manifest_sha256: sha(0),
            assets,
            albums,
            smart_albums: Vec::new(),
        }
    }

    fn library(contents: &[(u8, u8, Flag, &[&str])]) -> (OrganisationSnapshot, Vec<AssetId>) {
        let mut snapshot = OrganisationSnapshot::default();
        let mut ids = Vec::new();
        for (n, rating, flag, tags) in contents {
            let id = AssetId::new();
            snapshot.assets.insert(
                id,
                AssetMarks {
                    revision: 7,
                    rating: *rating,
                    favorite: false,
                    flag: *flag,
                },
            );
            snapshot.content.entry(sha(*n)).or_default().push(id);
            snapshot.tags.insert(id, tags.iter().map(|t| (*t).to_owned()).collect());
            ids.push(id);
        }
        (snapshot, ids)
    }

    #[test]
    fn fill_sets_only_missing_marks_and_adds_tags() {
        let (snapshot, ids) = library(&[(1, 0, Flag::None, &["Trip"]), (2, 3, Flag::Pick, &[])]);
        let ex = export(
            vec![
                record(1, 4, Flag::Pick, &["trip", "Rome"], &[]),
                record(2, 5, Flag::Reject, &[], &[]),
                record(9, 5, Flag::None, &[], &[]),
            ],
            Vec::new(),
        );
        let p = plan(&ex, &snapshot, &[], &[], &[], ApplyMode::Fill);
        assert_eq!((p.summary.matched, p.summary.unmatched), (2, 1));
        assert_eq!((p.summary.marks_changed, p.summary.marks_kept), (1, 1));
        assert_eq!(p.summary.tags_added, 1, "Trip exists (case ignored), Rome is new");
        assert_eq!(p.changes.len(), 1);
        let (version, change) = &p.changes[0];
        assert_eq!((version.id, version.revision), (ids[0], 7));
        assert_eq!((change.rating, change.flag), (Some(4), Some(Flag::Pick)));
        assert_eq!(change.add_tags.len(), 1);

        let p = plan(&ex, &snapshot, &[], &[], &[], ApplyMode::ExportWins);
        assert_eq!((p.summary.marks_changed, p.summary.marks_kept), (2, 0));
        let second = p.changes.iter().find(|(v, _)| v.id == ids[1]).unwrap();
        assert_eq!((second.1.rating, second.1.flag), (Some(5), Some(Flag::Reject)));
    }

    #[test]
    fn content_that_is_not_unique_is_left_out() {
        let (mut snapshot, _) = library(&[(1, 0, Flag::None, &[]), (2, 0, Flag::None, &[])]);
        // A second medium of the library with the content of #2.
        let extra = AssetId::new();
        snapshot.assets.insert(
            extra,
            AssetMarks {
                revision: 1,
                rating: 0,
                favorite: false,
                flag: Flag::None,
            },
        );
        snapshot.content.get_mut(&sha(2)).unwrap().push(extra);
        let ex = export(
            vec![
                record(1, 1, Flag::None, &[], &[]),
                record(1, 2, Flag::None, &[], &[]),
                record(2, 3, Flag::None, &[], &[]),
            ],
            Vec::new(),
        );
        let p = plan(&ex, &snapshot, &[], &[], &[], ApplyMode::Fill);
        assert_eq!((p.summary.matched, p.summary.ambiguous), (1, 2));
        assert_eq!(p.changes[0].1.rating, Some(1), "the first record wins");

        // Back into the same library: the record's own id settles duplicates.
        let mut own = record(2, 3, Flag::None, &[], &[]);
        own.id = extra;
        let p = plan(
            &export(vec![own], Vec::new()),
            &snapshot,
            &[],
            &[],
            &[],
            ApplyMode::Fill,
        );
        assert_eq!((p.summary.matched, p.summary.ambiguous), (1, 0));
        assert_eq!(p.changes[0].0.id, extra);
    }

    #[test]
    fn albums_are_matched_by_structure_and_created_parents_first() {
        let (snapshot, ids) = library(&[(1, 0, Flag::None, &[]), (2, 0, Flag::None, &[])]);
        let folder = AlbumId::new();
        let rome = AlbumId::new();
        let clash = AlbumId::new();
        let first = record(1, 0, Flag::None, &[], &[rome, clash]);
        let second = record(2, 0, Flag::None, &[], &[rome]);
        let albums = vec![
            ExportAlbumRecord {
                id: rome,
                parent_id: Some(folder),
                kind: AlbumKind::Album,
                name: "Rome".into(),
                path: "Trips/Rome".into(),
                order: vec![second.id, first.id],
                cover_id: Some(first.id),
            },
            ExportAlbumRecord {
                id: folder,
                parent_id: None,
                kind: AlbumKind::Folder,
                name: "Trips".into(),
                path: "Trips".into(),
                order: Vec::new(),
                cover_id: None,
            },
            ExportAlbumRecord {
                id: clash,
                parent_id: None,
                kind: AlbumKind::Album,
                name: "family".into(),
                path: "family".into(),
                order: Vec::new(),
                cover_id: None,
            },
        ];
        let lib = LibraryId::new();
        let existing = Album {
            id: AlbumId::new(),
            library_id: lib,
            parent_id: None,
            kind: AlbumKind::Folder,
            name: "Family".into(),
            revision: 1,
            count: 0,
            cover_id: None,
            cover_chosen: false,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH,
        };
        let ex = export(vec![first, second], albums);
        let p = plan(
            &ex,
            &snapshot,
            std::slice::from_ref(&existing),
            &[],
            &[],
            ApplyMode::Fill,
        );
        assert_eq!(p.albums.len(), 2);
        assert_eq!(p.albums[0].name.as_str(), "Trips", "parents first");
        assert_eq!(p.albums[1].parent, Some(AlbumTarget::New(0)));
        assert_eq!((p.summary.albums_created, p.summary.albums_skipped), (2, 1));
        assert_eq!(p.summary.album_items_added, 2);
        assert_eq!(p.items[0].2, vec![ids[1], ids[0]], "in the export's album order");
        assert_eq!(p.covers, vec![(AlbumTarget::New(1), "Trips/Rome".to_owned(), ids[0])]);
        assert_eq!(p.summary.covers_set, 1);
        assert!(p.issues.iter().any(|(_, item, _)| item == "family"));
    }

    #[test]
    fn manifest_and_files_are_checked() {
        let manifest = |version: u32, files: Vec<ExportFileSum>| {
            let mut ex = export(Vec::new(), Vec::new()).manifest;
            ex.format_version = version;
            ex.files = files;
            serde_json::to_vec(&ex).unwrap()
        };
        let sum = |path: &str, bytes: &[u8], sha: &str| ExportFileSum {
            path: path.into(),
            size: bytes.len() as u64,
            sha256: sha.into(),
        };
        let files: Vec<(&str, &[u8], &str)> = vec![
            ("assets.jsonl", b"", "a"),
            ("albums.json", b"[]", "b"),
            ("smart_albums.json", b"[]", "c"),
        ];
        let good = manifest(1, files.iter().map(|(n, b, s)| sum(n, b, s)).collect());
        assert!(LoadedExport::parse((&good, "m"), &files).is_ok());
        let newer = manifest(2, Vec::new());
        assert!(matches!(
            LoadedExport::parse((&newer, "m"), &files),
            Err(AppError::Unsupported(_))
        ));
        let mut changed = files.clone();
        changed[1] = ("albums.json", b"[ ]", "b");
        assert!(matches!(
            LoadedExport::parse((&good, "m"), &changed),
            Err(AppError::InvalidInput(_))
        ));
        assert!(LoadedExport::parse((b"{}", "m"), &files).is_err());
        let _ = SmartAlbumId::new();
    }
}

//! Ports implemented by adapters.

use crate::error::{AppError, AppResult};
use crate::model::*;
use async_trait::async_trait;
use imgstow_domain::{
    AccessMode, AlbumId, AlbumName, AssetId, Availability, ExportId, ImportId, JobId, JobStatus, LibraryId, LocationId,
    MediaFormat, RelativeMediaPath, SmartAlbumId, StorageRootId, TransferId,
};
use serde::Serialize;
use std::path::{Path, PathBuf};
use time::OffsetDateTime;
use tokio_util::sync::CancellationToken;
use utoipa::ToSchema;

/// Relational catalog: the authoritative view of libraries, assets and jobs.
#[async_trait]
pub trait CatalogRepository: Send + Sync {
    /// Database round trips since the start, for the metrics (0 if not counted).
    /// Closes the connections (and, on SQLite, releases the data directory).
    async fn shutdown(&self) {}

    fn round_trips(&self) -> u64 {
        0
    }
    async fn create_library(&self, library: &Library) -> AppResult<()>;
    async fn list_libraries(&self) -> AppResult<Vec<Library>>;
    async fn get_library(&self, id: LibraryId) -> AppResult<Option<Library>>;

    async fn insert_storage_root(&self, root: &StorageRoot) -> AppResult<()>;
    async fn list_storage_roots(&self, library: LibraryId) -> AppResult<Vec<StorageRoot>>;
    async fn get_storage_root(&self, id: StorageRootId) -> AppResult<Option<StorageRoot>>;
    async fn set_root_availability(&self, id: StorageRootId, availability: Availability) -> AppResult<()>;
    async fn set_root_scanned(&self, id: StorageRootId, at: OffsetDateTime) -> AppResult<()>;

    async fn find_location(&self, root: StorageRootId, path: &RelativeMediaPath) -> AppResult<Option<KnownLocation>>;
    /// Returns an existing location below the root whose collision key equals
    /// the given path's key but whose exact path differs.
    async fn find_colliding_path(&self, root: StorageRootId, path: &RelativeMediaPath) -> AppResult<Option<String>>;
    /// Inserts a new asset and its first location atomically.
    async fn insert_asset_with_location(&self, asset: &NewAsset, location: &NewLocation, job: JobId) -> AppResult<()>;
    /// Records changed content of an existing location (external modification)
    /// and refreshes the asset's metadata. The asset keeps its identity.
    #[allow(clippy::too_many_arguments)]
    async fn update_location_content(
        &self,
        location: LocationId,
        asset: AssetId,
        format: MediaFormat,
        metadata: &ExtractedMetadata,
        capture: &imgstow_domain::CaptureTime,
        size_bytes: u64,
        modified_at: Option<OffsetDateTime>,
        sha256: &str,
        job: JobId,
        metadata_version: u32,
        sidecar: Option<&SidecarFile>,
    ) -> AppResult<()>;
    /// Marks a location as seen by `job` (present again if it was missing) and
    /// records the current size and modification time.
    async fn mark_location_seen(
        &self,
        location: LocationId,
        job: JobId,
        size_bytes: u64,
        modified_at: Option<OffsetDateTime>,
    ) -> AppResult<()>;
    /// Marks present locations below the root that were not seen by `job` as
    /// missing. Only called after a complete scan of a reachable root.
    async fn mark_unseen_missing(&self, root: StorageRootId, job: JobId) -> AppResult<u64>;
    /// Finds the Live Photo pairs of a library again (ADR 0045); returns how
    /// many there are.
    async fn pair_live_photos(&self, library: LibraryId) -> AppResult<u64>;

    /// Timeline, newest first, optionally restricted to one folder.
    async fn list_assets(
        &self,
        library: LibraryId,
        filter: &TimelineFilter,
        start: &PageStart,
        limit: u32,
    ) -> AppResult<AssetPage>;
    /// Applies `changes` to every asset whose revision still matches, in one
    /// transaction; reports conflicts and unknown assets per item.
    async fn update_assets(
        &self,
        library: LibraryId,
        items: &[AssetVersion],
        changes: &AssetChanges,
    ) -> AppResult<BatchUpdateResult>;
    /// Revisions, marks, tags, content checksums and album items of every
    /// asset of a library.
    async fn organisation_snapshot(&self, library: LibraryId) -> AppResult<OrganisationSnapshot>;
    /// Tags of a library with their asset counts, sorted by path.
    async fn list_tags(&self, library: LibraryId) -> AppResult<Vec<TagCount>>;

    /// Moves media of `library` to the trash at `at`, or restores them when
    /// `at` is `None`. Returns how many changed state.
    async fn set_trashed(&self, library: LibraryId, ids: &[AssetId], at: Option<OffsetDateTime>) -> AppResult<u64>;
    /// Removes trashed media of `library` from the catalog (with their album,
    /// tag and location records) and records their files as excluded from
    /// scans. Media not in the trash are left alone. Files are never touched.
    async fn purge_trashed(&self, library: LibraryId, ids: &[AssetId]) -> AppResult<u64>;
    /// Up to `limit` trashed media of `library`, trashed before `before` if given.
    async fn trashed_assets(
        &self,
        library: LibraryId,
        before: Option<OffsetDateTime>,
        limit: u32,
    ) -> AppResult<Vec<AssetId>>;
    async fn set_trash_retention(&self, library: LibraryId, days: u32) -> AppResult<()>;
    async fn find_exclusion(&self, root: StorageRootId, path: &RelativeMediaPath) -> AppResult<Option<ExcludedFile>>;
    async fn remove_exclusion(&self, root: StorageRootId, path: &RelativeMediaPath) -> AppResult<()>;

    // ----- duplicates (LIB-03.5) -------------------------------------------------

    async fn duplicate_summary(&self, library: LibraryId) -> AppResult<DuplicateSummary>;
    /// Groups of media with the same content, largest first, after `after`
    /// (`(size, sha256)` of the last group of the previous page).
    async fn duplicate_groups(
        &self,
        library: LibraryId,
        after: Option<(u64, String)>,
        limit: u32,
        ignored: bool,
    ) -> AppResult<Vec<DuplicateKey>>;
    async fn set_duplicate_ignored(&self, library: LibraryId, sha256: &str, ignored: bool) -> AppResult<()>;
    /// In one transaction: checks that `keep` and `trash` are exactly media of
    /// the group outside the trash (`Conflict` otherwise), optionally merges
    /// the organisation of `trash` into `keep` (highest rating, favourite,
    /// tags, albums) and moves `trash` to the trash. Returns the media moved.
    async fn resolve_duplicates(
        &self,
        library: LibraryId,
        sha256: &str,
        keep: AssetId,
        trash: &[AssetId],
        merge: bool,
        at: OffsetDateTime,
    ) -> AppResult<u64>;

    // ----- map and server settings (LIB-02.6, ADR 0040) ---------------------------

    /// Media of the filter (its `area` is the visible part of the map) grouped
    /// into cells of `cell` degrees.
    async fn map_clusters(&self, library: LibraryId, filter: &TimelineFilter, cell: f64) -> AppResult<Vec<MapCluster>>;
    /// Media of the filter (without its `area`) with and without a position.
    async fn map_counts(&self, library: LibraryId, filter: &TimelineFilter) -> AppResult<(u64, u64)>;
    async fn server_setting(&self, key: &str) -> AppResult<Option<String>>;
    async fn put_server_setting(&self, key: &str, value: &str) -> AppResult<()>;

    // ----- similar photos (LIB-03.5, ADR 0039) -----------------------------------

    /// Media (photos) of any library whose content has no perceptual hash yet,
    /// in content order from `from` on. A content may come more than once.
    async fn unhashed_photos(&self, from: &str, limit: u32) -> AppResult<Vec<UnhashedPhoto>>;
    /// Stores a content's perceptual hash, or why it could not be computed.
    async fn put_perceptual_hash(
        &self,
        library: LibraryId,
        sha256: &str,
        result: Result<u64, &str>,
        generator: &str,
    ) -> AppResult<()>;
    /// Hashed photo contents of a library with their media outside the trash.
    async fn similar_candidates(&self, library: LibraryId) -> AppResult<Vec<SimilarCandidate>>;
    async fn similar_progress(&self, library: LibraryId) -> AppResult<SimilarProgress>;
    async fn similar_ignored(&self, library: LibraryId) -> AppResult<std::collections::HashSet<String>>;
    async fn set_similar_ignored(&self, library: LibraryId, contents: &[String], ignored: bool) -> AppResult<()>;

    // ----- metadata export (LIB-04.4) ---------------------------------------------

    async fn insert_export(&self, export: &Export) -> AppResult<()>;
    async fn get_export(&self, id: ExportId) -> AppResult<Option<Export>>;
    async fn list_exports(&self, library: LibraryId, limit: u32) -> AppResult<Vec<Export>>;
    async fn exports_with_status(&self, status: ExportStatus) -> AppResult<Vec<Export>>;
    /// Updates status, counts, folder name and message; sets `finished_at`
    /// unless the status is `running`.
    async fn update_export(&self, export: &Export) -> AppResult<()>;
    async fn count_export_assets(&self, library: LibraryId, include_trashed: bool) -> AppResult<u64>;
    /// Media of the library in id order after `after`, with tags, albums and locations.
    async fn export_assets(
        &self,
        library: LibraryId,
        include_trashed: bool,
        after: Option<AssetId>,
        limit: u32,
    ) -> AppResult<Vec<ExportAssetRow>>;

    // ----- managed import (journal, CAT-05) -------------------------------------

    async fn insert_import(&self, import: &Import) -> AppResult<()>;
    async fn get_import(&self, id: ImportId) -> AppResult<Option<Import>>;
    async fn list_imports(&self, library: LibraryId, limit: u32) -> AppResult<Vec<Import>>;
    /// Imports whose status is one of `status` (recovery after a restart).
    async fn imports_with_status(&self, status: &[ImportStatus]) -> AppResult<Vec<Import>>;
    async fn set_import_status(
        &self,
        id: ImportId,
        status: ImportStatus,
        plan_job: Option<JobId>,
        copy_job: Option<JobId>,
        message: Option<&str>,
    ) -> AppResult<()>;
    /// Removes the items of an import (a failed or discarded plan).
    async fn clear_import_items(&self, id: ImportId) -> AppResult<()>;
    async fn insert_import_items(&self, id: ImportId, items: &[NewImportItem]) -> AppResult<()>;
    /// A page of items in plan order, optionally of one action, after `after`.
    async fn list_import_items(
        &self,
        id: ImportId,
        action: Option<ImportAction>,
        after: Option<u64>,
        limit: u32,
    ) -> AppResult<Vec<ImportItem>>;
    /// Items to copy that are not committed yet, in plan order, after `after`.
    async fn pending_import_items(&self, id: ImportId, after: Option<u64>, limit: u32) -> AppResult<Vec<JournalItem>>;
    async fn set_import_item_state(
        &self,
        id: ImportId,
        seq: u64,
        state: ImportItemState,
        message: Option<&str>,
    ) -> AppResult<()>;
    /// Changes the target of a planned item (its name was taken meanwhile).
    async fn retarget_import_item(&self, id: ImportId, seq: u64, target: &RelativeMediaPath) -> AppResult<()>;
    /// Marks a planned item as a duplicate found while copying.
    async fn skip_import_item(&self, id: ImportId, seq: u64, duplicate_of: AssetId) -> AppResult<()>;
    /// Writes asset and location and marks the item committed, in one transaction.
    async fn commit_import_item(
        &self,
        id: ImportId,
        seq: u64,
        asset: &NewAsset,
        location: &NewLocation,
        job: JobId,
    ) -> AppResult<()>;
    async fn import_summary(&self, id: ImportId) -> AppResult<ImportSummary>;
    /// An asset of the library with this content, if any (duplicate check).
    async fn asset_with_content(&self, library: LibraryId, sha256: &str) -> AppResult<Option<AssetId>>;
    /// Whether a path is taken in a storage root: by a cataloged file (same
    /// collision key), or reserved by an unfinished import item of another
    /// import or by an unfinished transfer.
    async fn target_taken(
        &self,
        root: StorageRootId,
        path: &RelativeMediaPath,
        except: Option<ImportId>,
    ) -> AppResult<bool>;

    // ----- Google Takeout imports (ADR 0051) -----------------------------------------

    async fn set_import_media_root(&self, id: ImportId, root: &str) -> AppResult<()>;
    async fn set_import_trashed(&self, id: ImportId, trashed: u64) -> AppResult<()>;
    async fn insert_import_takeout(&self, id: ImportId, items: &[crate::takeout::TakeoutItem]) -> AppResult<()>;
    async fn import_takeout_item(&self, id: ImportId, seq: u64) -> AppResult<Option<crate::takeout::TakeoutItem>>;
    async fn import_takeout_effects(&self, id: ImportId) -> AppResult<Vec<crate::takeout::TakeoutEffect>>;

    // ----- offline copies (ADR 0050) -------------------------------------------------

    /// Pins (`pinned`) or unpins media and albums of a library. Ids of other
    /// libraries are ignored; albums must be albums, not album folders.
    async fn set_offline_pins(
        &self,
        library: LibraryId,
        assets: &[AssetId],
        albums: &[AlbumId],
        pinned: bool,
    ) -> AppResult<()>;
    /// Pinned media not in the trash, of one library or of all: pinned
    /// directly, in a pinned album, or the video of such a Live Photo.
    async fn offline_wanted(&self, library: Option<LibraryId>) -> AppResult<Vec<crate::offline::OfflineWanted>>;
    async fn pinned_albums(&self, library: LibraryId) -> AppResult<Vec<AlbumId>>;
    async fn libraries_with_pins(&self) -> AppResult<Vec<LibraryId>>;
    async fn offline_state(&self, asset: AssetId) -> AppResult<crate::offline::OfflineState>;
    /// Library, SHA-256 and format of an asset whose original is in the
    /// offline store.
    async fn offline_original(&self, asset: AssetId) -> AppResult<Option<(LibraryId, String, MediaFormat)>>;
    async fn record_offline_copy(&self, sha256: &str, size_bytes: u64) -> AppResult<()>;
    async fn forget_offline_copy(&self, sha256: &str) -> AppResult<()>;
    /// SHA-256 of every original in the offline store.
    async fn offline_copies(&self) -> AppResult<Vec<String>>;

    // ----- transfers (ADR 0049) ------------------------------------------------------

    /// One source per selected medium that is not in the trash: the readable
    /// copy to transfer (present, root not offline, not on the target; local
    /// folders first) and whether the target holds a copy already. Selected
    /// Live Photos bring their video along.
    async fn transfer_sources(
        &self,
        library: LibraryId,
        target: StorageRootId,
        assets: Option<&[AssetId]>,
        from_root: Option<StorageRootId>,
    ) -> AppResult<Vec<crate::transfer::TransferSource>>;
    /// Stores a planned transfer with its items in one transaction.
    async fn insert_transfer(
        &self,
        transfer: &crate::transfer::Transfer,
        items: &[crate::transfer::TransferItem],
    ) -> AppResult<()>;
    async fn get_transfer(&self, id: TransferId) -> AppResult<Option<crate::transfer::Transfer>>;
    /// Newest first.
    async fn list_transfers(&self, library: LibraryId, limit: u32) -> AppResult<Vec<crate::transfer::Transfer>>;
    async fn transfers_with_status(
        &self,
        status: crate::transfer::TransferStatus,
    ) -> AppResult<Vec<crate::transfer::Transfer>>;
    /// Sets the status; `job` is kept unless given.
    async fn set_transfer_status(
        &self,
        id: TransferId,
        status: crate::transfer::TransferStatus,
        job: Option<JobId>,
        message: Option<&str>,
    ) -> AppResult<()>;
    /// Items still to work on, by `seq` after `after`: planned, staged and
    /// published ones, and for a move committed ones (source not cleaned yet).
    async fn pending_transfer_items(
        &self,
        id: TransferId,
        after: Option<u64>,
        limit: u32,
    ) -> AppResult<Vec<crate::transfer::TransferItem>>;
    async fn set_transfer_item_state(
        &self,
        id: TransferId,
        seq: u64,
        state: crate::transfer::TransferItemState,
        message: Option<&str>,
    ) -> AppResult<()>;
    async fn retarget_transfer_item(&self, id: TransferId, seq: u64, target: &RelativeMediaPath) -> AppResult<()>;
    /// Adds the published copy as a location of the item's asset (verified
    /// now) and marks the item committed, in one transaction.
    async fn commit_transfer_item(&self, id: TransferId, seq: u64, location: &NewLocation, job: JobId)
    -> AppResult<()>;
    /// Removes the moved source's location and marks the item cleaned, in one
    /// transaction.
    async fn clean_transfer_item(&self, id: TransferId, seq: u64, source: LocationId) -> AppResult<()>;

    /// Smart albums of a library, sorted by name.
    async fn list_smart_albums(&self, library: LibraryId) -> AppResult<Vec<SmartAlbum>>;
    async fn get_smart_album(&self, id: SmartAlbumId) -> AppResult<Option<SmartAlbum>>;
    /// `Conflict` if another smart album of the library has the same name.
    async fn insert_smart_album(
        &self,
        library: LibraryId,
        name: &AlbumName,
        rule: &SmartRule,
    ) -> AppResult<SmartAlbumId>;
    /// `Conflict` on a stale revision or a taken name.
    async fn update_smart_album(&self, id: SmartAlbumId, update: &SmartAlbumUpdate) -> AppResult<()>;
    async fn delete_smart_album(&self, id: SmartAlbumId, revision: u64) -> AppResult<()>;

    // Edit variants (EDIT-01, CAT-06, ADR 0034).
    async fn edit_variants(&self, asset: AssetId) -> AppResult<Vec<crate::edit::EditVariant>>;
    async fn edit_variant(&self, variant: imgstow_domain::EditVariantId)
    -> AppResult<Option<crate::edit::EditVariant>>;
    /// Fails with a conflict when the name is taken or `max_variants` exist.
    async fn create_edit_variant(
        &self,
        asset: AssetId,
        name: &str,
        recipe: Option<&imgstow_domain::EditRecipe>,
        max_variants: usize,
    ) -> AppResult<crate::edit::EditVariant>;
    /// Saves the next revision after the head, drops the redo branch and keeps
    /// at most `max_revisions`.
    async fn save_edit(
        &self,
        variant: imgstow_domain::EditVariantId,
        revision: u64,
        recipe: &imgstow_domain::EditRecipe,
        max_revisions: u32,
    ) -> AppResult<crate::edit::EditVariant>;
    async fn step_edit(
        &self,
        variant: imgstow_domain::EditVariantId,
        revision: u64,
        step: crate::edit::EditStep,
    ) -> AppResult<crate::edit::EditVariant>;
    async fn rename_edit_variant(
        &self,
        variant: imgstow_domain::EditVariantId,
        revision: u64,
        name: &str,
    ) -> AppResult<crate::edit::EditVariant>;
    /// Returns the asset the variant belonged to.
    async fn delete_edit_variant(&self, variant: imgstow_domain::EditVariantId, revision: u64) -> AppResult<AssetId>;
    async fn edit_history(&self, variant: imgstow_domain::EditVariantId) -> AppResult<Vec<crate::edit::EditRevision>>;
    /// The edited variants of these media (for exports), in no set order.
    async fn edited_variants(&self, assets: &[AssetId]) -> AppResult<Vec<crate::edit::EditVariant>>;
    // Sidecars next to files in managed folders (LIB-04.2, ADR 0038).
    /// Present files in available managed roots whose sidecar is due, among
    /// `assets` (all when `None`), at most `limit`.
    async fn pending_sidecars(
        &self,
        assets: Option<&[AssetId]>,
        limit: u32,
    ) -> AppResult<Vec<crate::model::PendingSidecar>>;
    /// Records the outcome for a location: the asset revision handled and why
    /// the sidecar was left unchanged (if it was). The sidecar's own file
    /// information stays with the scan, which reads a new sidecar like any other.
    async fn finish_sidecar(
        &self,
        location: imgstow_domain::LocationId,
        revision: u64,
        error: Option<&str>,
    ) -> AppResult<()>;

    // Edit presets (EDIT-01, ADR 0037).
    /// All presets, sorted by name.
    async fn edit_presets(&self) -> AppResult<Vec<crate::preset::EditPreset>>;
    async fn edit_preset(&self, id: imgstow_domain::EditPresetId) -> AppResult<Option<crate::preset::EditPreset>>;
    /// Fails with a conflict when the name is taken or `max_presets` exist.
    async fn create_edit_preset(
        &self,
        name: &str,
        recipe: &imgstow_domain::EditRecipe,
        max_presets: usize,
    ) -> AppResult<crate::preset::EditPreset>;
    /// `Conflict` on a stale revision or a taken name.
    async fn update_edit_preset(
        &self,
        id: imgstow_domain::EditPresetId,
        revision: u64,
        name: Option<&str>,
        recipe: Option<&imgstow_domain::EditRecipe>,
    ) -> AppResult<crate::preset::EditPreset>;
    async fn delete_edit_preset(&self, id: imgstow_domain::EditPresetId, revision: u64) -> AppResult<()>;
    /// Cameras, lenses and formats of a library, most frequent first.
    async fn facets(&self, library: LibraryId, limit: u32) -> AppResult<Facets>;

    /// Albums and album folders of a library, sorted by name.
    async fn list_albums(&self, library: LibraryId) -> AppResult<Vec<Album>>;
    async fn get_album(&self, id: AlbumId) -> AppResult<Option<Album>>;
    /// Creates an album or folder. `Conflict` if a sibling has the same name;
    /// the parent must be a folder of the same library.
    async fn insert_album(
        &self,
        library: LibraryId,
        parent: Option<AlbumId>,
        kind: AlbumKind,
        name: &AlbumName,
    ) -> AppResult<AlbumId>;
    /// Renames, moves and/or sets the cover; `Conflict` if the revision is not current.
    async fn update_album(&self, id: AlbumId, update: &AlbumUpdate) -> AppResult<()>;
    /// Deletes an album (only its assignments, never media) or an empty folder.
    async fn delete_album(&self, id: AlbumId, revision: u64) -> AppResult<()>;
    /// The media of every album of `library` in manual order (trashed media
    /// only with `include_trashed`).
    async fn album_orders(
        &self,
        library: LibraryId,
        include_trashed: bool,
    ) -> AppResult<std::collections::HashMap<AlbumId, Vec<AssetId>>>;
    /// Moves media of an album in its manual order; `Conflict` on a stale
    /// revision. Returns the media moved (others were not in the album).
    async fn reorder_album_items(&self, id: AlbumId, change: &AlbumReorder) -> AppResult<u64>;
    async fn change_album_items(
        &self,
        library: LibraryId,
        album: AlbumId,
        add: &[AssetId],
        remove: &[AssetId],
    ) -> AppResult<AlbumItemsResult>;
    /// Media per local capture day, in the filter's order.
    async fn timeline_days(&self, library: LibraryId, filter: &TimelineFilter) -> AppResult<Vec<DayCount>>;
    /// Present files per folder of a storage root.
    async fn folder_counts(&self, root: StorageRootId) -> AppResult<Vec<FolderCount>>;
    async fn get_asset(&self, id: AssetId) -> AppResult<Option<AssetDetail>>;
    /// Location suitable for reading the original: present and on a root that
    /// is not known to be offline.
    async fn readable_location(
        &self,
        asset: AssetId,
    ) -> AppResult<Option<(StorageRoot, RelativeMediaPath, String, MediaFormat)>>;

    async fn create_job(&self, job: &Job) -> AppResult<()>;
    /// Replaces the filter rules of a storage root (ADR 0024).
    async fn set_scan_filter(&self, root: StorageRootId, filter: &imgstow_domain::ScanFilter) -> AppResult<()>;
    /// Sets the minutes between automatic rescans of a root (`None`: manual only).
    async fn set_auto_scan(&self, root: StorageRootId, minutes: Option<u32>) -> AppResult<()>;
    /// Storage roots of every library with automatic rescans.
    async fn auto_scan_roots(&self) -> AppResult<Vec<StorageRoot>>;
    /// Present copies of trashed media (`None`: the whole trash) in managed folders.
    async fn managed_copies(&self, library: LibraryId, ids: Option<&[AssetId]>) -> AppResult<Vec<ManagedCopy>>;
    /// What removing these trashed media for good would touch.
    async fn purge_preview(&self, library: LibraryId, ids: Option<&[AssetId]>) -> AppResult<PurgePreview>;
    /// Journals files about to be deleted (state `planned`); returns journal ids.
    async fn plan_file_deletions(&self, library: LibraryId, copies: &[ManagedCopy]) -> AppResult<Vec<i64>>;
    /// Closes a journaled deletion: `deleted`, `gone`, `kept` or `failed`.
    async fn finish_file_deletion(&self, id: i64, state: &str, message: Option<&str>) -> AppResult<()>;
    /// Cataloged files of a root in path order, after `after` (integrity check).
    async fn root_files(&self, root: StorageRootId, after: Option<&str>, limit: u32) -> AppResult<Vec<CatalogedFile>>;
    /// Another present copy with this content in the library: folder name and path.
    async fn other_copy(
        &self,
        library: LibraryId,
        sha256: &str,
        except: LocationId,
    ) -> AppResult<Option<(String, String)>>;
    async fn insert_findings(&self, job: JobId, findings: &[IntegrityFinding]) -> AppResult<()>;
    async fn findings(&self, job: JobId, kind: Option<FindingKind>, limit: u32) -> AppResult<Vec<IntegrityFinding>>;
    async fn finding_counts(&self, job: JobId) -> AppResult<Vec<FindingCount>>;
    /// The database's own consistency check; `["ok"]` when sound.
    async fn quick_check(&self) -> AppResult<Vec<String>>;
    /// The deletion journal of a library, newest first.
    async fn file_deletions(&self, library: LibraryId, limit: u32) -> AppResult<Vec<FileDeletionEntry>>;
    /// Closes deletions left open by an interrupted run as `failed`.
    async fn close_open_file_deletions(&self, message: &str) -> AppResult<u64>;
    /// Size of one present copy of every medium of a library (the bytes a full
    /// export copies), trashed media included on request.
    async fn original_bytes(&self, library: LibraryId, include_trashed: bool) -> AppResult<u64>;
    /// The most recent scan job of a storage root.
    async fn latest_scan_job(&self, root: StorageRootId) -> AppResult<Option<Job>>;
    /// Ends a paused job as cancelled with `message` (a newer scan replaced it).
    async fn close_paused_job(&self, id: JobId, message: &str) -> AppResult<()>;
    /// Sets a paused or interrupted job running again (`Conflict` otherwise).
    async fn reopen_job(&self, id: JobId) -> AppResult<()>;
    /// Present locations of a root that `job` has not seen, with their paths.
    async fn unseen_locations(&self, root: StorageRootId, job: JobId) -> AppResult<Vec<(LocationId, String)>>;
    /// Marks these present locations missing; returns how many changed.
    async fn mark_locations_missing(&self, ids: &[LocationId]) -> AppResult<u64>;
    async fn update_job_progress(&self, id: JobId, progress: &JobProgress) -> AppResult<()>;
    async fn finish_job(
        &self,
        id: JobId,
        status: JobStatus,
        progress: &JobProgress,
        message: Option<&str>,
    ) -> AppResult<()>;
    /// Records a per-item problem. Warnings do not count as errors.
    async fn add_job_issue(&self, id: JobId, severity: IssueSeverity, item: &str, message: &str) -> AppResult<()>;
    async fn get_job(&self, id: JobId) -> AppResult<Option<Job>>;
    async fn list_job_issues(&self, id: JobId, limit: u32) -> AppResult<Vec<JobItemIssue>>;
    async fn list_jobs(&self, library: LibraryId, limit: u32) -> AppResult<Vec<Job>>;
    async fn active_job_for_root(&self, root: StorageRootId) -> AppResult<Option<JobId>>;
    /// Marks jobs left in `running`/`queued` by a previous process as interrupted.
    async fn mark_stale_jobs_interrupted(&self) -> AppResult<u64>;

    async fn get_derivative(
        &self,
        library: LibraryId,
        sha256: &str,
        variant: &str,
    ) -> AppResult<Option<DerivativeRecord>>;
    async fn put_derivative(
        &self,
        library: LibraryId,
        sha256: &str,
        variant: &str,
        record: &DerivativeRecord,
    ) -> AppResult<()>;

    async fn append_audit(&self, action: &str, subject: &str, details: serde_json::Value) -> AppResult<()>;

    /// Writes a consistent snapshot of the whole catalog to `target` (which
    /// must not exist) and summarizes the written file (ADR 0061).
    async fn snapshot_to(&self, target: &std::path::Path) -> AppResult<crate::backup::SnapshotSummary>;
    /// File name of the snapshot in a backup folder.
    fn snapshot_file(&self) -> &'static str {
        crate::backup::CATALOG_FILE
    }

    // Server accounts and sessions (IAM-01.2, ADR 0054).
    async fn count_users(&self) -> AppResult<u64>;
    /// Fails with a conflict when the user name is taken, or with `first`
    /// when any account exists already (checked in the same transaction).
    async fn create_user(&self, user: &crate::accounts::NewUserRecord, first: bool)
    -> AppResult<crate::accounts::User>;
    /// By the lower-case user name.
    async fn user_record_by_name(&self, username_key: &str) -> AppResult<Option<crate::accounts::UserRecord>>;
    async fn user_record(&self, id: imgstow_domain::UserId) -> AppResult<Option<crate::accounts::UserRecord>>;
    /// Sorted by user name.
    async fn list_users(&self) -> AppResult<Vec<crate::accounts::User>>;
    /// Fails with a conflict on another revision, or when no enabled
    /// administrator would be left; disabling deletes the account's sessions.
    async fn update_user(
        &self,
        id: imgstow_domain::UserId,
        revision: u64,
        update: &crate::accounts::UserUpdate,
    ) -> AppResult<crate::accounts::User>;
    /// Replaces the password hash and deletes the account's sessions except `keep`.
    async fn set_password(
        &self,
        id: imgstow_domain::UserId,
        password_hash: &str,
        keep: Option<imgstow_domain::SessionId>,
    ) -> AppResult<()>;
    /// Stores a session; the oldest sessions of the account beyond
    /// `max_per_user` are deleted.
    async fn create_session(
        &self,
        session: &crate::accounts::SessionRecord,
        token_hash: &str,
        max_per_user: usize,
    ) -> AppResult<()>;
    async fn session_by_token(
        &self,
        token_hash: &str,
    ) -> AppResult<Option<(crate::accounts::SessionRecord, crate::accounts::UserRecord)>>;
    async fn touch_session(&self, id: imgstow_domain::SessionId, at: time::OffsetDateTime) -> AppResult<()>;
    async fn delete_session(&self, id: imgstow_domain::SessionId) -> AppResult<()>;
    /// Deletes the account's sessions except `keep`; returns how many.
    async fn delete_sessions_of(
        &self,
        user: imgstow_domain::UserId,
        keep: Option<imgstow_domain::SessionId>,
    ) -> AppResult<u64>;
    async fn list_sessions(&self, user: imgstow_domain::UserId) -> AppResult<Vec<crate::accounts::SessionRecord>>;

    // Roles per library (IAM-01.3, ADR 0055).
    /// The library a resource belongs to (`Library` and `Upload` are
    /// resolved by the application).
    async fn library_of(&self, resource: crate::access::Resource) -> AppResult<Option<LibraryId>>;
    async fn library_role(
        &self,
        library: LibraryId,
        user: imgstow_domain::UserId,
    ) -> AppResult<Option<crate::access::LibraryRole>>;
    async fn member_libraries(
        &self,
        user: imgstow_domain::UserId,
    ) -> AppResult<Vec<(LibraryId, crate::access::LibraryRole)>>;
    /// Sorted by display name.
    async fn library_members(&self, library: LibraryId) -> AppResult<Vec<crate::access::LibraryMember>>;
    /// Adds or changes a membership. Fails with a conflict when the library
    /// would be left without an administrator.
    async fn set_library_member(
        &self,
        library: LibraryId,
        user: imgstow_domain::UserId,
        role: crate::access::LibraryRole,
        at: time::OffsetDateTime,
    ) -> AppResult<()>;
    /// Whether there was such a membership. Fails with a conflict when the
    /// library would be left without an administrator.
    async fn remove_library_member(&self, library: LibraryId, user: imgstow_domain::UserId) -> AppResult<bool>;
    /// The account's own stars and favourite for those of `assets` it marked.
    async fn personal_marks(
        &self,
        user: imgstow_domain::UserId,
        assets: &[AssetId],
    ) -> AppResult<std::collections::HashMap<AssetId, (u8, bool)>>;
    /// Sets the account's own marks of those `assets` that are in `library`
    /// (absent values: as before, else the shared ones); returns them.
    async fn set_personal_marks(
        &self,
        user: imgstow_domain::UserId,
        library: LibraryId,
        assets: &[AssetId],
        rating: Option<u8>,
        favorite: Option<bool>,
        at: OffsetDateTime,
    ) -> AppResult<Vec<AssetId>>;
    /// Removes the account's own stars and favourite of `assets`, so that it
    /// sees the shared marks again.
    async fn clear_personal_marks(&self, user: imgstow_domain::UserId, assets: &[AssetId]) -> AppResult<()>;
    // ----- share links (ADR 0057) -----
    async fn insert_share_link(&self, link: &crate::share::ShareLink, token_hash: &str) -> AppResult<()>;
    async fn get_share_link(&self, id: imgstow_domain::ShareLinkId) -> AppResult<Option<crate::share::ShareLink>>;
    async fn share_link_by_hash(&self, token_hash: &str) -> AppResult<Option<crate::share::ShareLink>>;
    async fn share_links_of_album(&self, album: AlbumId) -> AppResult<Vec<crate::share::ShareLink>>;
    async fn share_links_of_library(&self, library: LibraryId) -> AppResult<Vec<crate::share::ShareLink>>;
    async fn revoke_share_link(&self, id: imgstow_domain::ShareLinkId, at: OffsetDateTime) -> AppResult<()>;
    async fn touch_share_link(&self, id: imgstow_domain::ShareLinkId, at: OffsetDateTime) -> AppResult<()>;
    /// How many of `assets` (distinct) belong to `library`.
    async fn count_assets_in_library(&self, library: LibraryId, assets: &[AssetId]) -> AppResult<u64>;
    /// Makes `user` the administrator of every library without members.
    async fn adopt_libraries(&self, user: imgstow_domain::UserId, at: time::OffsetDateTime) -> AppResult<u64>;
}

/// A file discovered while walking a storage root.
#[derive(Debug, Clone)]
pub struct DiscoveredFile {
    pub path: RelativeMediaPath,
    pub format: MediaFormat,
    pub size_bytes: u64,
    pub modified_at: Option<OffsetDateTime>,
    /// XMP sidecar next to the file (`<name>.xmp`, else `<stem>.xmp`).
    pub sidecar: Option<SidecarFile>,
}

#[derive(Debug, Clone)]
pub enum ScanEvent {
    File(DiscoveredFile),
    /// An entry or folder that could not be read. The walk is incomplete, so
    /// no location below the root may be marked missing afterwards.
    Problem {
        item: String,
        message: String,
    },
    /// An entry that was read but cannot be cataloged (for example a name that
    /// is not valid UTF-8). Reported as a warning; the walk stays complete.
    Skipped {
        item: String,
        message: String,
    },
}

/// Capabilities of a storage provider, versioned with the API.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub struct StorageCapabilities {
    pub version: u32,
    pub read: bool,
    pub write: bool,
    pub delete: bool,
    pub range_read: bool,
    pub list: bool,
    pub atomic_rename: bool,
    pub local_path_access: bool,
}

/// Identity of a managed folder as found on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RootMarker {
    /// The marker names this root.
    Matches,
    /// The marker names another root: a different folder or drive is mounted here.
    Other(String),
    /// The work area exists but has no marker (set up before markers existed).
    Unmarked,
    /// No work area: an empty mount point, or not a managed folder at all.
    Missing,
}

/// Keeps a folder watched while it lives.
pub type WatchHandle = Box<dyn std::any::Any + Send>;

/// Access to the content below storage roots.
#[async_trait]
pub trait StorageProvider: Send + Sync {
    fn capabilities(&self, access: AccessMode) -> StorageCapabilities;

    /// Resolves and validates a user-supplied folder location and returns its
    /// canonical form. Fails when the folder does not exist or is unreadable.
    async fn resolve_folder(&self, location: &str) -> AppResult<PathBuf>;

    /// Checks whether the root is currently reachable.
    async fn check_available(&self, root: &StorageRoot) -> AppResult<()>;

    /// Walks the root and sends discovered media files. Blocking work runs on
    /// a blocking thread. Symbolic links are not followed.
    async fn scan(
        &self,
        root: &StorageRoot,
        events: tokio::sync::mpsc::Sender<ScanEvent>,
        cancel: CancellationToken,
    ) -> AppResult<()>;

    /// Computes the SHA-256 of an original (hex, lowercase).
    async fn sha256(&self, root: &StorageRoot, path: &RelativeMediaPath) -> AppResult<String>;

    /// Returns a local file path for reading the original by external tools.
    /// Enforces that the result stays inside the root (no symlink escape).
    async fn local_file(&self, root: &StorageRoot, path: &RelativeMediaPath) -> AppResult<PathBuf>;

    /// Reads `name` (a single file name, no folders) from an export folder that
    /// was already resolved and checked against the folder policy. Returns the
    /// bytes and their SHA-256; refuses links, non-files and files over
    /// `max_bytes`.
    async fn read_export_file(&self, folder: &Path, name: &str, max_bytes: u64) -> AppResult<(Vec<u8>, String)>;

    /// Reads a sidecar file below the root, at most `max_bytes` (larger files are
    /// refused with `InvalidInput`). Only reads; sidecars are never written here.
    async fn read_sidecar(&self, root: &StorageRoot, path: &RelativeMediaPath, max_bytes: u64) -> AppResult<Vec<u8>>;

    // ----- writes, only below managed (read-write) roots --------------------

    /// Writes an XMP sidecar below a managed root atomically: the bytes go into
    /// a temporary file that replaces `path` only when complete and flushed.
    /// Refused below referenced roots and when `path` is a link or a folder.
    async fn write_sidecar(
        &self,
        _root: &StorageRoot,
        _path: &RelativeMediaPath,
        _bytes: Vec<u8>,
    ) -> AppResult<SidecarFile> {
        Err(crate::AppError::Unavailable(
            "this storage cannot write sidecars".into(),
        ))
    }

    /// Validates a folder for a new managed root without changing anything:
    /// an existing empty folder, or a new folder in an existing parent. Returns
    /// the canonical path it will have.
    async fn managed_folder_candidate(&self, location: &str) -> AppResult<PathBuf>;

    /// Creates the folder from [`Self::managed_folder_candidate`] if needed
    /// (it must still be empty), the hidden work area for staging and the
    /// marker with the root's id (ADR 0027).
    async fn prepare_managed_folder(&self, folder: &Path, root: StorageRootId) -> AppResult<()>;

    /// What a managed root's folder says about its identity (ADR 0027).
    async fn root_marker(&self, root: &StorageRoot) -> AppResult<RootMarker>;

    /// Deletes a file of a managed root when it still has the cataloged size and
    /// modification time; never follows links, never touches referenced roots.
    async fn delete_managed_file(
        &self,
        root: &StorageRoot,
        path: &RelativeMediaPath,
        size_bytes: u64,
        modified_at: Option<time::OffsetDateTime>,
    ) -> AppResult<FileDeletion>;

    /// Writes the identity marker into the existing work area of a managed root.
    async fn write_root_marker(&self, root: &StorageRoot) -> AppResult<()>;

    /// Size and modification time of a file below a root, `None` when there is
    /// no regular file (missing, or a link in its place). Links are not followed.
    async fn stat_file(
        &self,
        root: &StorageRoot,
        path: &RelativeMediaPath,
    ) -> AppResult<Option<(u64, Option<time::OffsetDateTime>)>>;

    /// Watches a root recursively and sends its id after changes below it
    /// (ADR 0031). Changes in imgstow's own work area are left out. Watching
    /// stops when the returned handle is dropped. `Unsupported` where the
    /// provider or the file system cannot report changes.
    fn watch_root(
        &self,
        root: &StorageRoot,
        changed: tokio::sync::mpsc::UnboundedSender<imgstow_domain::StorageRootId>,
    ) -> AppResult<WatchHandle> {
        let _ = (root, changed);
        Err(crate::AppError::Unsupported(
            "this storage cannot report changes".into(),
        ))
    }

    /// Checks an S3 connection (allowed endpoint, objects of the prefix can be
    /// listed with these credentials) and keeps the credentials in the
    /// provider's secret store under `connection.credential_id` (STO-02, ADR
    /// 0047). `Unavailable` where the installation has no S3 provider.
    async fn connect_s3(
        &self,
        connection: &crate::s3::S3Connection,
        credentials: &crate::s3::S3Credentials,
    ) -> AppResult<()> {
        let _ = (connection, credentials);
        Err(crate::AppError::Unavailable(
            "S3 storage is not available in this installation".into(),
        ))
    }

    /// Removes stored credentials; unknown ids are not an error.
    async fn forget_credentials(&self, credential_id: &str) -> AppResult<()> {
        let _ = credential_id;
        Ok(())
    }

    /// Free bytes for this user on the volume holding `dir`; `None` where the
    /// platform is not supported yet.
    async fn free_space(&self, dir: &Path) -> AppResult<Option<u64>>;

    /// Creates and removes a small file in `dir`: fails when it is not writable.
    async fn probe_writable(&self, dir: &Path) -> AppResult<()>;

    /// Whether a file or folder exists at `path` below the root.
    async fn exists(&self, root: &StorageRoot, path: &RelativeMediaPath) -> AppResult<bool>;

    /// Size and modification time of a file below the root.
    async fn stat(&self, root: &StorageRoot, path: &RelativeMediaPath) -> AppResult<(u64, Option<OffsetDateTime>)>;

    /// Copies a file from `source` into the staging area of the managed
    /// `target` as `<staging>.part` (never replacing a file), keeps the source's
    /// modification time, flushes it to disk and returns the SHA-256 of the
    /// bytes read from the source.
    async fn stage_copy(
        &self,
        source: &StorageRoot,
        path: &RelativeMediaPath,
        target: &StorageRoot,
        staging: &str,
    ) -> AppResult<String>;

    /// SHA-256 of a staged file read back from disk (verification).
    async fn staged_sha256(&self, target: &StorageRoot, staging: &str) -> AppResult<Option<String>>;

    /// Moves a staged file to `path` without replacing anything (`Conflict`
    /// when the path is taken) and flushes the folder.
    async fn publish_staged(&self, target: &StorageRoot, staging: &str, path: &RelativeMediaPath) -> AppResult<()>;

    /// Removes a staged file; a missing file is not an error.
    async fn discard_staged(&self, target: &StorageRoot, staging: &str) -> AppResult<()>;

    /// Like [`Self::stage_copy`], from a local file that another provider
    /// handed out with [`Self::local_file`] (copies between kinds of
    /// storage, ADR 0048).
    async fn stage_file(&self, file: &Path, target: &StorageRoot, staging: &str) -> AppResult<String> {
        let _ = (file, staging);
        Err(AppError::Unsupported(format!(
            "copying into '{}' from another kind of storage is not supported",
            target.display_name
        )))
    }

    /// Checks that a managed root can be written to and returns its free
    /// bytes, `None` when unknown or unlimited (object storage).
    async fn writable_space(&self, root: &StorageRoot) -> AppResult<Option<u64>> {
        let location = Path::new(&root.location);
        self.probe_writable(location).await?;
        self.free_space(location).await
    }

    /// Sets up a new managed root in object storage: its place must be empty
    /// and writable; the identity marker is written (ADR 0048).
    /// Whether a local folder holds a Google Takeout export (IMP-03, ADR 0051).
    async fn detect_takeout(&self, _folder: &Path) -> AppResult<crate::takeout::TakeoutSource> {
        Ok(crate::takeout::TakeoutSource::None)
    }

    /// Extracts Takeout archives into `dest`, an empty folder imgstow made.
    async fn extract_takeout(
        &self,
        _parts: &[PathBuf],
        _dest: &Path,
        _limits: crate::takeout::ExtractLimits,
    ) -> AppResult<crate::takeout::ExtractReport> {
        Err(AppError::Unsupported(
            "Google Takeout archives cannot be read here".into(),
        ))
    }

    /// The sidecars and albums of an extracted Google Photos folder.
    async fn takeout_index(&self, _root: &Path) -> AppResult<crate::takeout::TakeoutIndex> {
        Err(AppError::Unsupported(
            "Google Takeout folders cannot be read here".into(),
        ))
    }

    /// Requests and bytes measured for a root since the start (STO-03), for
    /// providers that count them.
    fn usage(&self, _root: &StorageRoot) -> Option<StorageUsage> {
        None
    }

    /// Quotas and usage of the provided storage (ADR 0066), where there are any.
    fn provided_quota(&self) -> Option<crate::s3::ProvidedQuota> {
        None
    }

    async fn prepare_managed_root(&self, root: &StorageRoot) -> AppResult<()> {
        Err(AppError::Unsupported(format!(
            "'{}' cannot be set up as managed storage here",
            root.display_name
        )))
    }

    // ----- exports (outside storage roots) -------------------------------------

    /// Creates the new, empty folder `name` inside the existing folder `parent`
    /// (fails if it exists) and returns its path.
    async fn create_export_dir(&self, parent: &Path, name: &str) -> AppResult<PathBuf>;

    /// Writes files below an export folder, creating folders on the way.
    /// `rel` is a relative path with `/` separators. A new file must not exist
    /// yet; an `append` file is extended. Returns, per file, `None` when
    /// written or the reason it was skipped (for example, a name that collides
    /// on this file system).
    async fn write_export_files(&self, dir: &Path, files: Vec<ExportWrite>) -> AppResult<Vec<Option<String>>>;

    /// Copies an original into the export folder as `rel` (full export),
    /// keeping its modification time, and returns size and SHA-256 of the
    /// bytes read. `Ok(Err(reason))` when the original cannot be read (missing,
    /// offline, not a regular file) or `rel` was already written; errors
    /// writing the copy are `Err`.
    async fn copy_into_export(
        &self,
        root: &StorageRoot,
        path: &RelativeMediaPath,
        dir: &Path,
        rel: &str,
    ) -> AppResult<Result<ExportFileSum, String>>;

    /// Flushes one file of an export folder to disk.
    async fn flush_export_file(&self, dir: &Path, rel: &str) -> AppResult<()>;

    /// Flushes every file below the folder to disk and returns size and
    /// SHA-256 of each, read back from disk, sorted by path.
    async fn export_checksums(&self, dir: &Path) -> AppResult<Vec<ExportFileSum>>;

    /// Renames the finished export folder to `name` inside the same parent,
    /// never replacing anything (`name-2`, `name-3`, … when taken), and
    /// returns the name used.
    async fn finish_export_dir(&self, dir: &Path, name: &str) -> AppResult<String>;

    /// Removes an unfinished export folder. Only a folder named like one
    /// (`.imgstow-export-*.partial`) is removed; a missing one is not an error.
    async fn remove_partial_export(&self, dir: &Path) -> AppResult<()>;
}

/// One write into an export folder.
#[derive(Debug, Clone)]
pub struct ExportWrite {
    pub rel: String,
    pub bytes: Vec<u8>,
    pub append: bool,
}

/// A file of a finished export folder.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ExportFileSum {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

/// Reads technical and descriptive metadata from originals.
#[async_trait]
pub trait MetadataReader: Send + Sync {
    async fn read(&self, file: &Path, format: MediaFormat) -> AppResult<ExtractedMetadata>;

    /// Descriptive metadata of an XMP sidecar (its bytes, at most
    /// [`MAX_SIDECAR_BYTES`]). Readers without XMP support return nothing.
    fn parse_sidecar(&self, _xmp: &[u8]) -> AppResult<DescriptiveMetadata> {
        Ok(DescriptiveMetadata::default())
    }

    /// A sidecar with imgstow's marks merged into `existing` (LIB-04.2/04.3,
    /// ADR 0038): unknown content is kept, keywords and the rating are merged
    /// three-way. `Unsupported` when `existing` is not an XMP packet that can
    /// be changed safely.
    fn merge_sidecar(&self, _existing: Option<&[u8]>, _marks: &SidecarMarks) -> AppResult<Vec<u8>> {
        Err(crate::AppError::Unavailable(
            "this reader cannot write XMP sidecars".into(),
        ))
    }
}

/// The organisation imgstow writes into a sidecar (ADR 0038).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SidecarMarks {
    /// 0 to 5.
    pub rating: u8,
    pub favorite: bool,
    /// `none`, `pick` or `reject`.
    pub flag: String,
    /// Tag paths with `/` between levels.
    pub tags: Vec<String>,
}

impl SidecarMarks {
    /// Nothing to write: no sidecar is created for it.
    pub fn is_empty(&self) -> bool {
        self.rating == 0 && !self.favorite && self.flag == "none" && self.tags.is_empty()
    }
}

/// Largest XMP sidecar that is read; larger ones are reported and ignored.
pub const MAX_SIDECAR_BYTES: u64 = 1 << 20;

/// Renders derivatives (thumbnails) from originals into the cache.
#[async_trait]
pub trait ThumbnailRenderer: Send + Sync {
    /// Name and version of the generator, stored with each derivative.
    fn generator(&self) -> String;
    /// Renders a JPEG thumbnail whose longer edge is at most `max_edge` pixels,
    /// with EXIF orientation applied exactly once, to `output`.
    async fn render(&self, file: &Path, format: MediaFormat, max_edge: u32, output: &Path) -> AppResult<()>;
    /// Renders a photo with an edit recipe applied (EDIT-01) as a JPEG to
    /// `output`: at most `max_edge` pixels on the longer side before the
    /// geometry is applied, or the full resolution when `None`. The recipe is
    /// valid. The original is only read.
    async fn render_edit(
        &self,
        _file: &Path,
        _format: MediaFormat,
        _recipe: &imgstow_domain::EditRecipe,
        _max_edge: Option<u32>,
        _output: &Path,
    ) -> AppResult<()> {
        Err(crate::AppError::Unavailable("this renderer cannot apply edits".into()))
    }
    /// A JPEG thumbnail or preview of `file` with `recipe` applied: at most
    /// `max_edge` pixels on the longer side of the edited (cropped) picture.
    /// The original is only read.
    async fn render_edited_derivative(
        &self,
        _file: &Path,
        _format: MediaFormat,
        _recipe: &imgstow_domain::EditRecipe,
        _max_edge: u32,
        _output: &Path,
    ) -> AppResult<()> {
        Err(crate::AppError::Unavailable("this renderer cannot apply edits".into()))
    }
    /// Renders `file` at full resolution with `recipe` applied, shrinks it to
    /// `encoding.max_edge` and writes it to `output` in the chosen format with
    /// an embedded sRGB profile and no other metadata. The original is only read.
    async fn export_edit(
        &self,
        _file: &Path,
        _format: MediaFormat,
        _recipe: &imgstow_domain::EditRecipe,
        _encoding: &crate::photo_export::PhotoEncoding,
        _output: &Path,
    ) -> AppResult<()> {
        Err(crate::AppError::Unavailable(
            "this renderer cannot export edited photos".into(),
        ))
    }
    /// Perceptual hash (dHash, 64 bits) of a photo for finding similar
    /// pictures (LIB-03.5, ADR 0039): the picture, upright, shrunk on load to 9×8
    /// grey values; bit `8·row + column` is set when a value is brighter than
    /// its right neighbour. Temporary files go into `scratch`.
    async fn perceptual_hash(&self, _file: &Path, _format: MediaFormat, _scratch: &Path) -> AppResult<u64> {
        Err(crate::AppError::Unavailable(
            "this renderer cannot compare pictures".into(),
        ))
    }
    /// Converts a video into a WebM preview with VP9 and Opus (VID-01.1, ADR
    /// 0042) at `output`, reporting progress from 0 to 1 and stopping when
    /// `cancel` fires. The result is checked before this returns; the
    /// original is only read.
    async fn convert_video_preview(
        &self,
        _file: &Path,
        _request: &crate::video::VideoPreviewRequest,
        _output: &Path,
        _progress: &(dyn Fn(f32) + Send + Sync),
        _cancel: &tokio_util::sync::CancellationToken,
    ) -> AppResult<()> {
        Err(crate::AppError::Unavailable(
            "this renderer cannot convert videos".into(),
        ))
    }
    /// Converts a video for export (VID-01.2, ADR 0044) with its recipe
    /// applied into `output`, reporting progress from 0 to 1 and stopping when
    /// `cancel` fires. The result is checked before this returns; the
    /// original is only read.
    async fn export_video(
        &self,
        _file: &Path,
        _job: &crate::video_export::VideoJob,
        _output: &Path,
        _progress: &(dyn Fn(f32) + Send + Sync),
        _cancel: &tokio_util::sync::CancellationToken,
    ) -> AppResult<()> {
        Err(crate::AppError::Unavailable(
            "this renderer cannot export videos".into(),
        ))
    }
    /// Encoder names of the installed FFmpeg (ADR 0044), `None` when unknown.
    fn video_encoders(&self) -> Option<std::collections::BTreeSet<String>> {
        None
    }
    /// Codec names the installed FFmpeg decodes in software (MED-01.3), `None`
    /// when unknown.
    fn video_decoders(&self) -> Option<std::collections::BTreeSet<String>> {
        None
    }
    /// Availability of the external tools this renderer relies on.
    async fn tools(&self) -> Vec<ToolStatus>;
}

/// Requests to a storage and bytes moved, measured since the start.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct StorageUsage {
    pub requests: u64,
    pub bytes_downloaded: u64,
    pub bytes_uploaded: u64,
}

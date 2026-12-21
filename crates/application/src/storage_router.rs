//! One [`StorageProvider`] over several (ADR 0047): calls about a storage root
//! go to the provider of its kind; calls about local folders (exports, folder
//! checks, free space) go to the file system provider.

use crate::model::{FileDeletion, ProviderKind, SidecarFile, StorageRoot};
use crate::ports::{
    ExportFileSum, ExportWrite, RootMarker, ScanEvent, StorageCapabilities, StorageProvider, WatchHandle,
};
use crate::s3::{S3Connection, S3Credentials};
use crate::{AppError, AppResult};
use async_trait::async_trait;
use imgstow_domain::{AccessMode, RelativeMediaPath, StorageRootId};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use time::OffsetDateTime;
use tokio_util::sync::CancellationToken;

/// Routes storage calls by provider kind.
pub struct StorageRouter {
    filesystem: Arc<dyn StorageProvider>,
    s3: Option<Arc<dyn StorageProvider>>,
}

impl StorageRouter {
    pub fn new(filesystem: Arc<dyn StorageProvider>) -> Self {
        Self { filesystem, s3: None }
    }

    /// Adds the provider of S3 roots.
    pub fn with_s3(mut self, s3: Arc<dyn StorageProvider>) -> Self {
        self.s3 = Some(s3);
        self
    }

    fn of(&self, kind: ProviderKind) -> AppResult<&dyn StorageProvider> {
        match kind {
            ProviderKind::Filesystem => Ok(self.filesystem.as_ref()),
            ProviderKind::S3 => self
                .s3
                .as_deref()
                .ok_or_else(|| AppError::Unavailable("S3 storage is not available in this installation".into())),
        }
    }

    fn root(&self, root: &StorageRoot) -> AppResult<&dyn StorageProvider> {
        self.of(root.provider)
    }
}

#[async_trait]
impl StorageProvider for StorageRouter {
    fn capabilities(&self, access: AccessMode) -> StorageCapabilities {
        self.filesystem.capabilities(access)
    }

    async fn resolve_folder(&self, location: &str) -> AppResult<PathBuf> {
        self.filesystem.resolve_folder(location).await
    }

    async fn check_available(&self, root: &StorageRoot) -> AppResult<()> {
        self.root(root)?.check_available(root).await
    }

    async fn scan(
        &self,
        root: &StorageRoot,
        events: tokio::sync::mpsc::Sender<ScanEvent>,
        cancel: CancellationToken,
    ) -> AppResult<()> {
        self.root(root)?.scan(root, events, cancel).await
    }

    async fn sha256(&self, root: &StorageRoot, path: &RelativeMediaPath) -> AppResult<String> {
        self.root(root)?.sha256(root, path).await
    }

    async fn local_file(&self, root: &StorageRoot, path: &RelativeMediaPath) -> AppResult<PathBuf> {
        self.root(root)?.local_file(root, path).await
    }

    async fn read_export_file(&self, folder: &Path, name: &str, max_bytes: u64) -> AppResult<(Vec<u8>, String)> {
        self.filesystem.read_export_file(folder, name, max_bytes).await
    }

    async fn read_sidecar(&self, root: &StorageRoot, path: &RelativeMediaPath, max_bytes: u64) -> AppResult<Vec<u8>> {
        self.root(root)?.read_sidecar(root, path, max_bytes).await
    }

    async fn write_sidecar(
        &self,
        root: &StorageRoot,
        path: &RelativeMediaPath,
        bytes: Vec<u8>,
    ) -> AppResult<SidecarFile> {
        self.root(root)?.write_sidecar(root, path, bytes).await
    }

    async fn managed_folder_candidate(&self, location: &str) -> AppResult<PathBuf> {
        self.filesystem.managed_folder_candidate(location).await
    }

    async fn prepare_managed_folder(&self, folder: &Path, root: StorageRootId) -> AppResult<()> {
        self.filesystem.prepare_managed_folder(folder, root).await
    }

    async fn root_marker(&self, root: &StorageRoot) -> AppResult<RootMarker> {
        self.root(root)?.root_marker(root).await
    }

    async fn delete_managed_file(
        &self,
        root: &StorageRoot,
        path: &RelativeMediaPath,
        size_bytes: u64,
        modified_at: Option<OffsetDateTime>,
    ) -> AppResult<FileDeletion> {
        self.root(root)?
            .delete_managed_file(root, path, size_bytes, modified_at)
            .await
    }

    async fn write_root_marker(&self, root: &StorageRoot) -> AppResult<()> {
        self.root(root)?.write_root_marker(root).await
    }

    async fn stat_file(
        &self,
        root: &StorageRoot,
        path: &RelativeMediaPath,
    ) -> AppResult<Option<(u64, Option<OffsetDateTime>)>> {
        self.root(root)?.stat_file(root, path).await
    }

    fn watch_root(
        &self,
        root: &StorageRoot,
        changed: tokio::sync::mpsc::UnboundedSender<StorageRootId>,
    ) -> AppResult<WatchHandle> {
        self.root(root)?.watch_root(root, changed)
    }

    async fn connect_s3(&self, connection: &S3Connection, credentials: &S3Credentials) -> AppResult<()> {
        self.of(ProviderKind::S3)?.connect_s3(connection, credentials).await
    }

    async fn forget_credentials(&self, credential_id: &str) -> AppResult<()> {
        match &self.s3 {
            Some(s3) => s3.forget_credentials(credential_id).await,
            None => Ok(()),
        }
    }

    async fn free_space(&self, dir: &Path) -> AppResult<Option<u64>> {
        self.filesystem.free_space(dir).await
    }

    async fn detect_takeout(&self, folder: &Path) -> AppResult<crate::takeout::TakeoutSource> {
        self.filesystem.detect_takeout(folder).await
    }

    async fn extract_takeout(
        &self,
        parts: &[std::path::PathBuf],
        dest: &Path,
        limits: crate::takeout::ExtractLimits,
    ) -> AppResult<crate::takeout::ExtractReport> {
        self.filesystem.extract_takeout(parts, dest, limits).await
    }

    async fn takeout_index(&self, root: &Path) -> AppResult<crate::takeout::TakeoutIndex> {
        self.filesystem.takeout_index(root).await
    }

    async fn probe_writable(&self, dir: &Path) -> AppResult<()> {
        self.filesystem.probe_writable(dir).await
    }

    async fn exists(&self, root: &StorageRoot, path: &RelativeMediaPath) -> AppResult<bool> {
        self.root(root)?.exists(root, path).await
    }

    async fn stat(&self, root: &StorageRoot, path: &RelativeMediaPath) -> AppResult<(u64, Option<OffsetDateTime>)> {
        self.root(root)?.stat(root, path).await
    }

    async fn stage_copy(
        &self,
        source: &StorageRoot,
        path: &RelativeMediaPath,
        target: &StorageRoot,
        staging: &str,
    ) -> AppResult<String> {
        if source.provider != target.provider {
            // Through a local file: the source's provider confines the path
            // (or downloads the object), the target's provider stages it.
            let file = self.root(source)?.local_file(source, path).await?;
            return self.root(target)?.stage_file(&file, target, staging).await;
        }
        self.root(target)?.stage_copy(source, path, target, staging).await
    }

    async fn stage_file(&self, file: &Path, target: &StorageRoot, staging: &str) -> AppResult<String> {
        self.root(target)?.stage_file(file, target, staging).await
    }

    async fn writable_space(&self, root: &StorageRoot) -> AppResult<Option<u64>> {
        self.root(root)?.writable_space(root).await
    }

    async fn prepare_managed_root(&self, root: &StorageRoot) -> AppResult<()> {
        self.root(root)?.prepare_managed_root(root).await
    }

    fn usage(&self, root: &StorageRoot) -> Option<crate::ports::StorageUsage> {
        self.root(root).ok()?.usage(root)
    }

    fn provided_quota(&self) -> Option<crate::s3::ProvidedQuota> {
        self.s3.as_ref()?.provided_quota()
    }

    async fn staged_sha256(&self, target: &StorageRoot, staging: &str) -> AppResult<Option<String>> {
        self.root(target)?.staged_sha256(target, staging).await
    }

    async fn publish_staged(&self, target: &StorageRoot, staging: &str, path: &RelativeMediaPath) -> AppResult<()> {
        self.root(target)?.publish_staged(target, staging, path).await
    }

    async fn discard_staged(&self, target: &StorageRoot, staging: &str) -> AppResult<()> {
        self.root(target)?.discard_staged(target, staging).await
    }

    async fn create_export_dir(&self, parent: &Path, name: &str) -> AppResult<PathBuf> {
        self.filesystem.create_export_dir(parent, name).await
    }

    async fn write_export_files(&self, dir: &Path, files: Vec<ExportWrite>) -> AppResult<Vec<Option<String>>> {
        self.filesystem.write_export_files(dir, files).await
    }

    async fn copy_into_export(
        &self,
        root: &StorageRoot,
        path: &RelativeMediaPath,
        dir: &Path,
        rel: &str,
    ) -> AppResult<Result<ExportFileSum, String>> {
        self.root(root)?.copy_into_export(root, path, dir, rel).await
    }

    async fn flush_export_file(&self, dir: &Path, rel: &str) -> AppResult<()> {
        self.filesystem.flush_export_file(dir, rel).await
    }

    async fn export_checksums(&self, dir: &Path) -> AppResult<Vec<ExportFileSum>> {
        self.filesystem.export_checksums(dir).await
    }

    async fn finish_export_dir(&self, dir: &Path, name: &str) -> AppResult<String> {
        self.filesystem.finish_export_dir(dir, name).await
    }

    async fn remove_partial_export(&self, dir: &Path) -> AppResult<()> {
        self.filesystem.remove_partial_export(dir).await
    }
}

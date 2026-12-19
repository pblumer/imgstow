//! Native change notifications for folders with automatic rescans (LIB-01.4,
//! ADR 0031). A change below a watched folder starts an incremental scan once
//! the folder has been quiet for a moment; the periodic reconciliation
//! (ADR 0026) stays the safety net for file systems without notifications.

use std::collections::HashMap;
use std::time::Duration;

use imgstow_domain::{Availability, JobStatus, StorageRootId};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::AppError;
use crate::ports::WatchHandle;
use crate::service::App;

/// A folder must be quiet this long before its scan starts (copies of many
/// files arrive as a burst).
pub const QUIET: Duration = Duration::from_secs(5);
/// How often the set of watched folders is brought up to date.
const RECONCILE: Duration = Duration::from_secs(60);
/// How often pending changes are looked at.
const TICK: Duration = Duration::from_secs(1);

impl App {
    /// Watches every reachable folder with automatic rescans until `stop` is
    /// cancelled. `quiet` is the pause after the last change ([`QUIET`]).
    pub fn spawn_watchers(&self, stop: CancellationToken, quiet: Duration) {
        let app = self.clone();
        tokio::spawn(async move { app.run_watchers(stop, quiet).await });
    }

    async fn run_watchers(&self, stop: CancellationToken, quiet: Duration) {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<StorageRootId>();
        let mut watched: HashMap<StorageRootId, WatchHandle> = HashMap::new();
        // Folders that could not be watched: not tried again until their
        // settings or availability change.
        let mut refused: HashMap<StorageRootId, String> = HashMap::new();
        let mut pending: HashMap<StorageRootId, Instant> = HashMap::new();
        let mut reconcile = tokio::time::interval(RECONCILE);
        reconcile.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                () = stop.cancelled() => break,
                _ = reconcile.tick() => self.reconcile_watches(&tx, &mut watched, &mut refused).await,
                Some(root) = rx.recv() => {
                    if watched.contains_key(&root) {
                        pending.insert(root, Instant::now());
                    }
                }
                _ = tick.tick() => {
                    let now = Instant::now();
                    let due: Vec<StorageRootId> = pending
                        .iter()
                        .filter(|(_, last)| now.duration_since(**last) >= quiet)
                        .map(|(root, _)| *root)
                        .collect();
                    for root in due {
                        if self.scan_after_change(root).await {
                            pending.remove(&root);
                        } else {
                            // Busy: try again after another quiet period.
                            pending.insert(root, now);
                        }
                    }
                }
            }
        }
    }

    /// Watches the folders with automatic rescans that are reachable, and
    /// stops watching the others.
    async fn reconcile_watches(
        &self,
        tx: &tokio::sync::mpsc::UnboundedSender<StorageRootId>,
        watched: &mut HashMap<StorageRootId, WatchHandle>,
        refused: &mut HashMap<StorageRootId, String>,
    ) {
        let roots = match self.inner.catalog.auto_scan_roots().await {
            Ok(roots) => roots,
            Err(err) => {
                tracing::warn!(error = %err, "watched folders could not be read");
                return;
            }
        };
        let wanted: HashMap<StorageRootId, _> = roots
            .into_iter()
            .filter(|r| r.auto_scan_minutes.is_some() && r.availability == Availability::Online)
            .map(|r| (r.id, r))
            .collect();
        watched.retain(|id, _| wanted.contains_key(id));
        refused.retain(|id, _| wanted.contains_key(id));
        for (id, root) in wanted {
            if watched.contains_key(&id) || refused.contains_key(&id) {
                continue;
            }
            match self.inner.storage.watch_root(&root, tx.clone()) {
                Ok(handle) => {
                    tracing::info!(folder = %root.display_name, "watching for changes");
                    watched.insert(id, handle);
                }
                Err(err) => {
                    tracing::info!(folder = %root.display_name, error = %err, "not watched; periodic rescans only");
                    refused.insert(id, err.to_string());
                }
            }
        }
    }

    /// Starts the scan of a changed folder. `false` when it has to wait (a job
    /// of the folder is running); a paused scan is left to the user.
    async fn scan_after_change(&self, root: StorageRootId) -> bool {
        if let Ok(Some(latest)) = self.inner.catalog.latest_scan_job(root).await
            && latest.status == JobStatus::Paused
        {
            return true;
        }
        match self.start_scan(root).await {
            Ok(job) => {
                tracing::info!(job = %job.id, "rescan after changes started");
                true
            }
            Err(AppError::Conflict(_)) => false,
            Err(err) => {
                tracing::warn!(error = %err, "rescan after changes not started");
                true
            }
        }
    }
}

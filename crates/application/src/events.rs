//! Change notifications for clients (job progress), delivered by the API as
//! server-sent events. Events are hints with a current snapshot: a client that
//! misses some (lagging, reconnecting) re-reads the state through the API.

use crate::AppResult;
use crate::model::Job;
use crate::service::App;
use imgstow_domain::{AssetId, JobId, LibraryId};
use serde::Serialize;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

/// Buffered events per subscriber before it counts as lagging.
pub(crate) const EVENT_BUFFER: usize = 256;

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AppEvent {
    /// A job was created, made progress or finished.
    Job { job: Job },
    /// Ratings, flags or tags of these assets changed.
    Assets { library_id: LibraryId, ids: Vec<AssetId> },
    /// Albums were created, renamed, moved or deleted, or their media changed.
    Albums { library_id: LibraryId },
    /// The library's settings, members or roles changed (ADR 0060).
    Library { library_id: LibraryId },
}

impl AppEvent {
    pub fn library(&self) -> LibraryId {
        match self {
            AppEvent::Job { job } => job.library_id,
            AppEvent::Assets { library_id, .. }
            | AppEvent::Albums { library_id }
            | AppEvent::Library { library_id } => *library_id,
        }
    }
}

/// Events of one library, ending when the host shuts down.
pub struct LibraryEvents {
    library: LibraryId,
    receiver: broadcast::Receiver<AppEvent>,
    closed: CancellationToken,
}

/// What a subscriber receives next.
#[derive(Debug)]
pub enum Delivery {
    Event(AppEvent),
    /// Events were dropped because the subscriber was too slow; it should
    /// re-read the state.
    Missed,
}

impl LibraryEvents {
    /// The next event of the library, or `None` when the host shuts down.
    pub async fn next(&mut self) -> Option<Delivery> {
        loop {
            let received = tokio::select! {
                () = self.closed.cancelled() => return None,
                received = self.receiver.recv() => received,
            };
            match received {
                Ok(event) if event.library() == self.library => return Some(Delivery::Event(event)),
                Ok(_) => {}
                Err(broadcast::error::RecvError::Lagged(_)) => return Some(Delivery::Missed),
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }
}

impl App {
    /// Subscribes to the events of an existing library.
    pub async fn subscribe(&self, library: LibraryId) -> AppResult<LibraryEvents> {
        self.require_library(library).await?;
        Ok(LibraryEvents {
            library,
            receiver: self.inner.events.subscribe(),
            closed: self.inner.events_closed.clone(),
        })
    }

    /// Ends all event streams; called by the host before a graceful shutdown.
    pub fn close_events(&self) {
        self.inner.events_closed.cancel();
    }

    /// Ends the event streams and closes the catalog: for a host that stops
    /// serving this application while the process goes on (a disabled tenant).
    pub async fn close(&self) {
        self.close_events();
        self.inner.catalog.shutdown().await;
    }

    /// Announces changed assets (organisation fields); clients reload what they show.
    pub(crate) fn publish_assets(&self, library: LibraryId, ids: Vec<AssetId>) {
        // Marks may have changed: sidecars next to managed files follow (ADR 0038).
        self.request_sidecar_sync();
        // Media came, went or moved to the trash: groups of similar photos change (ADR 0039).
        self.inner
            .similar_generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if self.inner.events.receiver_count() > 0 {
            let _ = self.inner.events.send(AppEvent::Assets {
                library_id: library,
                ids,
            });
        }
    }

    /// Announces changed albums; clients reload the album list and album views.
    pub(crate) fn publish_albums(&self, library: LibraryId) {
        if self.inner.events.receiver_count() > 0 {
            let _ = self.inner.events.send(AppEvent::Albums { library_id: library });
        }
    }

    /// Announces changed settings, members or roles; clients reload the
    /// list of libraries and their role.
    pub(crate) fn publish_library(&self, library: LibraryId) {
        if self.inner.events.receiver_count() > 0 {
            let _ = self.inner.events.send(AppEvent::Library { library_id: library });
        }
    }

    /// Publishes the current state of a job. Failures to read it are logged
    /// only: events are hints, the catalog stays authoritative.
    pub(crate) async fn publish_job(&self, id: JobId) {
        if self.inner.events.receiver_count() == 0 {
            return;
        }
        match self.inner.catalog.get_job(id).await {
            Ok(Some(job)) => {
                let _ = self.inner.events.send(AppEvent::Job { job });
            }
            Ok(None) => {}
            Err(err) => tracing::debug!(job = %id, error = %err, "job event skipped"),
        }
    }
}

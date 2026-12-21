//! Application layer: use cases and the ports they depend on.
//!
//! Adapters (catalog, storage, metadata, media) implement the traits in
//! [`ports`]. Hosts (HTTP API, desktop, server) call the services in this
//! crate and contain no business logic of their own.

pub mod access;
pub mod accounts;
pub mod apply_export;
pub mod backup;
pub mod duplicates;
pub mod edit;
pub mod error;
pub mod events;
pub mod export;
pub mod export_import;
pub mod import;
pub mod integrity;
pub mod localtime;
pub mod map;
pub mod marks;
pub mod metrics;
pub mod model;
pub mod motion;
pub mod offline;
pub mod photo_export;
pub mod ports;
pub mod preset;
pub mod s3;
pub mod scan;
pub mod service;
pub mod share;
pub mod sidecars;
pub mod similar;
pub mod similar_index;
pub mod smart;
pub mod storage_router;
pub mod takeout;
pub mod thumbnails;
pub mod transfer;
pub mod trash;
pub mod upload;
pub mod video;
pub mod video_export;
pub mod video_preview;
pub mod watch;

pub use error::{AppError, AppResult};
pub use service::{App, AppConfig, FolderPolicy};

# Architecture decision records

Each ADR records one decision with its context, the alternatives considered and the
consequences. Status values: Proposed, Accepted, Superseded (with a link), Deprecated.
A decision is changed by a new ADR, not by rewriting an accepted one; small factual
corrections are fine.

| ADR | Title | Status |
| --- | --- | --- |
| [0001](0001-modular-monolith-ports-and-adapters.md) | Modular monolith with ports and adapters | Accepted |
| [0002](0002-sqlite-catalog-with-sqlx.md) | SQLite catalog with sqlx runtime queries | Accepted |
| [0003](0003-native-media-tools-as-subprocesses.md) | Native media tools as isolated subprocesses | Accepted |
| [0004](0004-referenced-folders-and-reconciliation.md) | Referenced folders are read-only; reconciliation never deletes | Accepted |
| [0005](0005-asset-identity-and-capture-time.md) | Asset identity, content hash and capture time provenance | Accepted |
| [0006](0006-local-api-security.md) | Local API security: access key, session cookie, request guards | Accepted |
| [0007](0007-shared-spa-and-generated-api-types.md) | One Svelte SPA for desktop and browser; API types generated from OpenAPI | Accepted |
| [0008](0008-desktop-host-on-embedded-loopback-api.md) | Desktop host loads the embedded loopback API | Accepted |
| [0009](0009-dependency-and-license-policy.md) | Dependency and license policy | Accepted |
| [0010](0010-physical-folder-tree.md) | Physical folder tree from stored parent paths | Accepted |
| [0011](0011-timeline-by-local-day-with-random-access.md) | Timeline by local capture day, day counts and random access | Accepted |
| [0012](0012-ratings-flags-tags-and-optimistic-concurrency.md) | Ratings, flags, tags and optimistic batch changes | Accepted |
| [0013](0013-albums-and-album-folders.md) | Albums and album folders | Accepted |
| [0014](0014-smart-albums-as-parameterized-rules.md) | Smart albums as parameterized rules | Accepted |
| [0015](0015-trash-at-catalog-level.md) | Trash at catalog level for referenced folders | Accepted |
| [0016](0016-managed-import-with-per-file-journal.md) | Managed folders and imports with a per-file journal | Accepted |
| [0017](0017-bit-identical-duplicates.md) | Bit-identical duplicates by content hash | Accepted |
| [0018](0018-metadata-export-and-xmp-sidecars.md) | Metadata export with XMP sidecars in the export | Accepted |
| [0019](0019-browser-e2e-and-decode-limits.md) | Browser end-to-end tests with Playwright, and decode limits | Accepted |
| [0020](0020-text-search-with-fts5-trigrams.md) | Text search with an FTS5 trigram index | Accepted |
| [0021](0021-descriptive-metadata-from-xmp-iptc-and-sidecars.md) | Descriptive metadata from XMP, IPTC-IIM and XMP sidecars | Accepted |
| [0022](0022-applying-an-export-to-a-library.md) | Applying an export to a library | Accepted |
| [0023](0023-manual-album-order-and-covers.md) | Manual album order and covers | Accepted |
| [0024](0024-scan-pause-resume-and-filter-rules.md) | Scan pause and resume, and filter rules per folder | Accepted |
| [0025](0025-resource-limits-cache-budget-and-metrics.md) | Resource limits, thumbnail cache budget and metrics | Accepted |
| [0026](0026-periodic-reconciliation.md) | Periodic reconciliation of referenced folders | Accepted |
| [0027](0027-checks-before-writing-to-storage.md) | Checks before writing to storage | Accepted |
| [0028](0028-deleting-files-from-managed-folders.md) | Deleting files from managed folders | Accepted |
| [0029](0029-integrity-report.md) | Integrity report | Accepted |
| [0030](0030-browser-upload.md) | Browser upload | Accepted |
| [0031](0031-native-folder-watcher.md) | Native folder watcher | Accepted |
| [0032](0032-product-license-agpl.md) | Product license: AGPL-3.0 | Accepted |
| [0033](0033-edit-render-engine.md) | Edit render engine | Accepted |
| [0034](0034-edit-variants-and-revisions.md) | Edit variants and revisions | Accepted |
| [0035](0035-photo-export.md) | Export of edited photos | Accepted |
| [0036](0036-edited-thumbnails.md) | Edited photos in the grid and the viewer | Accepted |
| [0037](0037-edit-presets.md) | Edit presets | Accepted |
| [0038](0038-xmp-sidecars-next-to-managed-files.md) | XMP sidecars next to files in managed folders | Accepted |
| [0039](0039-similar-photos-by-perceptual-hash.md) | Similar photos by perceptual hash | Accepted |
| [0040](0040-map-view-and-tile-consent.md) | Map view with an offline outline and tiles only after consent | Accepted |
| [0041](0041-property-tests-for-untrusted-parsers.md) | Property tests for parsers of untrusted input | Accepted |
| [0042](0042-video-playback-and-converted-previews.md) | Video playback from originals or converted previews | Accepted |
| [0043](0043-video-edits-in-the-recipe.md) | Video edits as part of the edit recipe | Accepted |
| [0044](0044-video-export.md) | Video export and conversion | Accepted |
| [0045](0045-live-and-motion-photos.md) | Live Photos and Motion Photos | Accepted |
| [0046](0046-guarded-ffmpeg-input.md) | Guarded FFmpeg input | Accepted |
| [0047](0047-s3-storage-provider.md) | S3 storage provider | Accepted |
| [0048](0048-managed-s3-storage.md) | Managed S3 storage | Accepted |
| [0049](0049-transfers-between-storage.md) | Transfers between storage: copy, move, replicate | Accepted |
| [0050](0050-offline-copies-and-storage-usage.md) | Offline copies, storage filter and measured usage | Accepted |
| [0051](0051-google-takeout-import.md) | Google Takeout import | Accepted |
| [0052](0052-apple-photos-export-import.md) | Import of Apple Photos exports: sidecars and Live Photos | Accepted |
| [0053](0053-own-export-import-and-device-access.md) | Importing imgstow's own exports; no native MTP/PTP | Accepted |
| [0054](0054-server-accounts-and-sessions.md) | Server accounts and sessions | Accepted |
| [0055](0055-library-roles-and-access-checks.md) | Library roles and access checks | Accepted |
| [0056](0056-personal-marks.md) | Personal stars and favourites | Accepted |
| [0057](0057-share-links.md) | Share links | Accepted |
| [0058](0058-remote-mode-tls-and-image.md) | Remote mode, TLS and the server image | Accepted |
| [0059](0059-api-compatibility-and-server-windows.md) | API compatibility and servers in the desktop | Accepted |
| [0060](0060-several-people-at-once.md) | Several people at once | Accepted |
| [0061](0061-backup-and-restore.md) | Backup and restore of the catalog | Accepted |
| [0062](0062-phones-and-tablets.md) | Phones and tablets | Accepted |
| [0063](0063-postgresql-catalog-from-shared-queries.md) | A PostgreSQL catalog from the same queries | Accepted |
| [0064](0064-tenants-of-the-cloud-profile.md) | Tenants of the cloud profile | Accepted |
| [0065](0065-provided-storage-and-own-buckets.md) | Provided storage and own buckets in the cloud profile | Accepted |
| [0066](0066-quotas-of-provided-storage.md) | Quotas of the provided storage | Accepted |
| [0067](0067-cloud-compose-profile.md) | The cloud Compose profile | Accepted |
| [0068](0068-versions-and-releases.md) | Versions and releases | Accepted |
| [0069](0069-packaging.md) | Packaging | Accepted |
| [0070](0070-notices-and-sbom.md) | Third-party notices and SBOM | Accepted |
| [0071](0071-requests-per-client-address.md) | Requests per client address | Accepted |
| [0072](0072-encoder-of-the-system.md) | MP4 export with the encoder of the system | Accepted |
| [0073](0073-media-tools-for-windows.md) | Media tools in the Windows installer | Accepted |
| [0074](0074-media-tools-for-macos.md) | Media tools in the macOS app | Accepted |
| [0075](0075-network-volumes-on-macos-and-windows.md) | Recognising network volumes on macOS and Windows | Accepted |
| [0076](0076-camera-raw-metadata-and-colours.md) | Camera RAW: metadata and colours | Accepted |

Template:

```markdown
# NNNN Title

- Status: Proposed | Accepted | Superseded by NNNN
- Date: YYYY-MM-DD
- Requirements: IDs from docs/planning/development-program.md

## Context
## Decision
## Alternatives considered
## Consequences
```

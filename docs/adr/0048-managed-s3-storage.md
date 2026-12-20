# 0048 Managed S3 storage

- Status: Accepted
- Date: 2026-12-20
- Requirements: STO-02 (S3 also as primary storage), IMP-01 (verified,
  idempotent, resumable imports), LIB-04.2 (sidecars of managed files), QA-03
- Builds on: ADR 0027 (managed folders), ADR 0030 (import journal), ADR 0038
  (sidecars), ADR 0047 (S3 provider)

## Context

ADR 0047 catalogs buckets read-only. The specification also allows S3 as
primary storage: imports copy into it, marks go into sidecars next to the
media, and purging may delete what imgstow wrote. The import journal (ADR
0030) assumes a file system: a staged copy is verified, then moved into place
without replacing anything, and every step can be repeated after a crash.

S3 has no rename and no partial objects. A write replaces an object unless the
request is conditional. A crash can come after an upload succeeded but before
the journal recorded it. An ETag is not a content hash, and many
S3-compatible services do not support every newer feature.

## Decision

- **Opt-in per root.** «Add S3 storage» has the option «Import into this
  storage (managed)». The bucket or folder must be empty (imgstow's work area
  aside), the key must be able to write and delete, and the place must not
  carry another root's marker. A probe object is written and deleted, then
  the marker `<prefix>.imgstow/root` with the root's id. Referenced S3 roots
  stay read-only: every write is refused with `Forbidden`.
- **Staged locally, verified, then published.** The import journal is
  unchanged. Staging copies the source into a local staging folder
  (`<data>/cache/s3-staging/<root>/`) and computes its SHA-256; verification
  reads the staged file back. Copies between kinds of storage go through a
  local file that the source's provider hands out (confined for folders), so
  the router needs no knowledge of either side.
- **Publishing never replaces an object.** The upload is conditional
  (`If-None-Match: *`). Files up to 16 MiB go in one request, larger ones in
  16 MiB parts. Every request carries the SHA-256 of its bytes, which the
  service checks. A multipart upload is invisible until it is completed, and
  completion is conditional too. A failed upload is aborted.
- **Idempotent after a crash.** The object carries imgstow's SHA-256 as
  metadata (`x-amz-meta-imgstow-sha256`). When the key is taken, imgstow
  compares size and that hash. If they match, its own upload made it before
  the crash, and publishing counts as done. Otherwise the key belongs to
  another file: `Conflict`, and the journal picks the next free name as for
  folders. Objects that others put there are never taken for imgstow's.
- **No download of its own uploads.** After publishing, the staged file
  becomes the cached original with the object's size and ETag. Metadata,
  thumbnails and video previews read it from there.
- **Capture time.** S3 sets an object's time to the upload time. An import
  takes the source file's time when the medium has no capture time of its
  own. For folders this changes nothing, because the copy keeps the time.
  Object times are compared in whole seconds, as listings and HEAD report
  them differently.
- **Sidecars** are written in one request, which replaces the object as a
  whole. There is no half-written sidecar.
- **Deleting only the checked object.** Purging compares size and time with
  the catalog, as for folders, and deletes conditionally on the ETag it saw
  (`If-Match`). A service without conditional deletes ignores the header; the
  check before still applies. The cached copy is dropped.
- **No free space to check.** The writable check of a managed root becomes a
  method of the provider: folders keep the free-space reserve; S3 probes with
  a small object and has no limit.
- **Choosing the target.** With more than one managed storage, the import
  dialog asks where to copy to.

## Alternatives considered

- *Staging as an object in the work area and a server-side copy into place.*
  Saves local disk space, but a conditional CopyObject is not supported
  everywhere (the test server ignores it), objects over 5 GiB need part-wise
  copies, and the staging object would cost storage and requests twice.
- *A multipart upload to the final key as the staged state.* Elegant, but the
  journal can still pick another name after staging when the planned one is
  taken.
- *Trusting the ETag of single-part uploads as MD5.* Not true with
  server-side encryption (SSE-KMS) or on several S3-compatible services.

## Consequences

- An import into S3 needs local disk space for one file at a time (in the
  staging folder) and uploads every byte once. The originals cache keeps the
  uploaded files within its budget.
- Leftover multipart uploads after a crash during an upload are not visible
  and are not cleaned up by imgstow yet. A lifecycle rule of the bucket
  ("abort incomplete multipart uploads after 7 days") is recommended. A
  cleanup job may follow.
- Services without conditional writes would replace objects. AWS S3 and the
  test server support them; other S3-compatible services must be checked
  before they are recommended as managed storage.

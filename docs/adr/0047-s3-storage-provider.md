# 0047 S3 storage provider

- Status: Accepted
- Date: 2026-12-20
- Requirements: STO-02 (S3 and S3-compatible), QA-03 (storage contract tests),
  SEC-01 (secrets, SSRF), STO-03 (measured requests and bytes)

## Context

The specification treats S3 and S3-compatible object storage as equal to
folders, also as primary storage, through the AWS SDK for Rust. M4 starts with
the first part: cataloging an existing bucket, or a prefix of it, read-only.
Writing into a bucket (managed storage, imports, migration) follows in later
steps of M4.

An object store is not a file system. A key is not a path, there is no rename,
and listing is paged. External tools (libvips, FFmpeg) need a local file. An S3
ETag is not a content hash. Credentials are secrets. A user-supplied endpoint
can point at services the server should not reach (SSRF), for example the
cloud metadata address.

## Decision

- **A provider of its own.** `crates/storage-s3` implements the storage port
  with `aws-sdk-s3`. Default features are off: TLS is rustls with ring, so no
  AWS-LC C code is built. Licences stay within the policy (ADR 0009).
  `StorageRouter` in the application crate sends calls about a root to the
  provider of its kind, and calls about local folders (exports, free space) to
  the file system provider. A root's kind is stored with the root (`provider =
  's3'`).
- **The connection is in the catalog, the key is not.** A root stores
  endpoint, region, bucket, prefix, addressing and a credential id
  (`storage_roots.connection`, migration 0027). The key is kept by the provider
  in a file per root in `<data>/secrets` (folder 0700, file 0600 on Unix,
  written atomically). The key appears in no API response, OpenAPI example,
  log, audit entry or export. The OS keychain is a later option for the desktop.
- **Checked before kept.** Adding a root validates the input, checks the
  endpoint against the installation's policy and lists one object of the
  prefix with the key. Only then is the key stored and the root created. A
  wrong key is `403`, a missing bucket `404`, an unreachable service `503`.
  Common S3 error codes are explained in plain words.
- **Endpoint policy.** `https://` is required, except for this machine.
  Link-local addresses (cloud metadata), unspecified, multicast and broadcast
  addresses are never reached. Private networks and this machine are allowed
  by default (a NAS or a local S3 server), and the server can refuse them with
  `--s3-public-endpoints-only`. Plain HTTP in the local network needs
  `--s3-allow-http`. The policy is checked when a root is added. On every
  connection, a DNS resolver returns only allowed addresses, which also covers
  DNS rebinding. The SDK does not follow redirects.
- **Read-only cataloging.** A scan lists the prefix page by page (at most 1000
  objects per request). Keys ending in `/`, hidden names and NAS system folders
  are left out, and the folder rules of the root apply as for folders. The
  relative path of a medium is the key without the prefix. XMP sidecars are
  found by the same names as in folders.
- **Originals are downloaded into a bounded cache.** Hashing and metadata need
  the bytes. The first read streams the object into
  `<cache>/originals/<root>/`, computes SHA-256 on the way and keeps the
  object's size and ETag beside it. Later reads ask for the object's size and
  ETag (one `HEAD` request) and reuse the copy when both still match.
  Downloads are conditional on that ETag (`If-Match`), so a change during the
  download is not mixed in. The cache is kept within a budget
  (`--originals-cache-mb`, default 2 GiB), least recently used first. The ETag
  is never used as the content hash.
- **Measured, not estimated.** The provider counts requests and downloaded
  bytes; the counts are shown later in M4 (step 4).
- **Errors keep their meaning.** Refused access is `Forbidden`, a missing
  object `NotFound`, network trouble and throttling `Unavailable`. A root whose
  service cannot be reached becomes offline, and nothing is marked missing.
- **Contract tests against an S3 server in the test process.** `s3s-fs`
  (Apache-2.0) serves a temporary folder over HTTP with SigV4 authentication.
  The test server is only built with the `test-server` feature (tests and the
  E2E example program) and never in a release. A real, authorized AWS bucket
  is not used for now (owner decision, 2026-12-20); the tests are written so
  that one can be added. `s3s` depends on `chrono`, which RustSec marks as
  unmaintained (RUSTSEC-2026-0543, no vulnerability). Because the test server
  is never shipped, `deny.toml` ignores that advisory with this reason; it is
  removed when `s3s` drops `chrono` or the test server is replaced.

## Alternatives considered

- *MinIO or another S3 server in Docker for the tests.* Closer to a product,
  but needs an image pull locally and in CI. The owner chose the in-process
  server. A container job can be added later for wider coverage.
- *Presigned URLs for libvips/FFmpeg.* Would let the tools read with range
  requests. But FFmpeg's input is limited to local files (ADR 0046), and
  libvips needs a file. Downloading once into a bounded cache is simpler and
  safer.
- *Credentials in the catalog, encrypted.* The key to decrypt them would have
  to live beside the catalog anyway. Separate files keep catalog backups and
  exports free of secrets.
- *`aws-config` for credentials.* Pulls in profile files, environment
  variables and IMDS. imgstow asks for the key explicitly. Short-lived
  credentials and roles are a later option.

## Consequences

- Cataloging a bucket downloads every original once (for hash, metadata and
  thumbnail). Browsing afterwards uses the catalog and the thumbnail cache.
  Viewing an original may download it again after the cache trimmed it.
- S3 roots are read-only until managed S3 storage (M4 step 2). Imports,
  sidecar writes and deletions are refused there.
- Server and desktop always include the S3 provider. Without a root using it,
  it makes no connection.

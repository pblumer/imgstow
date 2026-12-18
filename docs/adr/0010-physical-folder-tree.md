# 0010 Physical folder tree from stored parent paths

- Status: Accepted
- Date: 2026-12-17
- Requirements: LIB-02.2

## Context

After the first real test, all photos of a referenced folder appeared in one flat
timeline. LIB-02 requires a physical folder tree; it was pulled forward from M1.

## Decision

- Each location stores `parent_path` (relative directory, `''` for the root), filled
  by migration 0002 for existing rows and indexed with the storage root.
- The tree is derived from present files: `GET /api/v1/folders/{id}/tree` groups counts
  by `parent_path` and adds intermediate folders without direct media, with direct and
  total counts, sorted case-insensitively.
- The timeline accepts `folder`, `path` and `recursive`; recursion uses
  `parent_path = ? OR parent_path LIKE ? ESCAPE '\'` with escaped wildcards. (Superseded
  by a range condition in ADR 0011.) Keyset
  paging stays; two static queries (with/without cursor) keep the index range scan.
- Folders without any media are not shown (the catalog does not record directories).

## Alternatives considered

- A `folders` table maintained during the scan: more state to reconcile; derivable data.
- Computing parents at query time with string functions: no index use.

## Consequences

- Empty directories are invisible; renaming a folder looks like missing + new files
  until move detection exists.
- For very deep or wide trees the endpoint returns the whole tree; lazy loading per
  level can be added if 100k-item tests show a need.

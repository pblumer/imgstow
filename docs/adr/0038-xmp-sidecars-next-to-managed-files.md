# 0038 XMP sidecars next to files in managed folders

- Status: Accepted
- Date: 2026-12-19
- Requirements: LIB-04.2 (non-destructive metadata changes via catalog and XMP
  sidecars, protected area for read-only sources), LIB-04.3 (respect existing
  sidecars, keep unknown namespaces, atomic writes), CAT-06

## Context

imgstow kept ratings, flags, favourites and tags only in its catalog and in
exports (ADR 0018). Other programs (Lightroom, darktable, digiKam, Capture One)
read and write the same information in XMP sidecars. Files in managed folders
belong to imgstow, so it may write next to them; referenced folders are never
written (ADR 0004). A sidecar may already exist and hold another program's work,
such as a darktable edit history, which must survive.

## Decision

- **Where.** Only next to files in managed folders. In referenced folders the
  catalog is the protected area and exports carry a sidecar per file (ADR 0018).
  The details of a medium say for each file where its marks are kept.
- **Which file.** The sidecar the scan read with the file. If there is none, one
  that appeared since then (`<name>.xmp`, then `<stem>.xmp`, the order in which
  the scan looks for them). If there is still none, a new `<name>.xmp`, which
  cannot collide with RAW+JPEG pairs. A file without any marks gets no new
  sidecar.
- **What.** `xmp:Rating`, keywords as `dc:subject` (leaves) and
  `lr:hierarchicalSubject` (`A|B`), and imgstow's own properties in
  `urn:imgstow:xmp:1.0/`: `Rating`, `Favorite`, `Flag` and `Tags` (what imgstow
  wrote last). Albums and edits are not written into sidecars.
- **Merge.**
  - Everything imgstow does not own is copied through unchanged: unknown
    namespaces, structures, comments and the packet wrapper.
  - imgstow's properties are removed wherever they are and written into one
    `rdf:Description` of its own. Descriptions left empty are dropped.
  - Rating and keywords are merged three-way against what imgstow wrote last:
    - a rating changed elsewhere stays until it is changed in imgstow;
    - keywords added or removed in imgstow are applied to the sidecar's current
      keywords, and other programs' keywords stay.
  - Merging the same marks again gives the same bytes, and an unchanged sidecar
    is not rewritten.
- **Refusals.** A sidecar that is not UTF-8 XMP with an `rdf:RDF` element,
  contains a document type declaration, is larger than 1 MiB or is a link or a
  folder is left as it is. The reason is stored with the file and shown in the
  details; the marks stay in the catalog. The merged result is parsed again
  before it is written.
- **Atomic write.**
  - The sidecar goes into a new file in the managed folder's work area
    (`.imgstow/staging`) and is flushed there. It then replaces the target by a
    rename, and the folder is flushed.
  - When the target lies on another volume (a folder mounted inside the
    managed folder), the temporary file is a hidden file next to the target
    instead.
- **When.**
  - A sync runs in the background after every change of marks (batch changes,
    duplicate resolution, imports, presets and edits announce their media),
    after each scan of a managed folder and at start.
  - Each file location records the asset revision it was synced for. Files
    whose asset has another revision are due, so a stop between a catalog
    change and the write is caught up at the next start.
  - One sync runs at a time; requests during a run cause one more run.
  - The query starts from managed roots, so libraries without managed folders
    read no file rows.
- **Scan.** Sidecar file information stays with the scan: the next scan reads
  the written sidecar like any other (ADR 0021). Its values never override
  catalog marks.

## Consequences

- Marks made in imgstow show up in other programs that read sidecars, and their
  edits stay intact.
- A sidecar's rating or keywords can differ from the catalog after another
  program changed them. imgstow shows the file's values separately (ADR 0021)
  and does not adopt them automatically.
- A failed write (sidecar not XMP, disk error) is retried after the next change
  of the medium's marks, not on a timer.
- Open:
  - When imgstow deletes a file from a managed folder (ADR 0028), its sidecar
    stays.
  - Writing marks into the files themselves (embedded XMP) is not done.
  - Upper-case `.XMP` sidecars that appear after a scan are not looked for
    before the next scan.

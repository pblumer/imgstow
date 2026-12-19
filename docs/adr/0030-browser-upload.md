# 0030 Browser upload

- Status: Accepted
- Date: 2026-12-19
- Requirements: IMP-01, LIB-01.2, CAT-05, SAFE-01

## Context

The import (ADR 0016) reads a folder the server can open: a memory card, a drive, a
phone folder. A browser on another device of the family, or a user who keeps photos in
the downloads folder of the computer that runs the browser, cannot name such a folder.
IMP-01 asks for drag and drop and browser upload, with the same dry run, duplicate
check, idempotence and safety as every other import.

## Decision

- **Uploads feed the ordinary import.** An upload is a staging folder in imgstow's
  data folder (`<data>/uploads/<id>/files/`, with `session.json`). The browser sends the
  files one by one (`PUT /uploads/{id}/files/{name}`, the body is the file), then
  `POST /uploads/{id}/import` plans an import with the staging folder as its source.
  Preview, duplicates, the verified copy into the managed folder, journal and
  recovery are those of ADR 0016; nothing reaches the library before the user starts
  the copy.
- **Streaming, bounded.** The body is written to disk as it arrives (no size limit of
  the JSON routes; up to 64 GiB per file). A file is written to a hidden temporary file
  and gets its name only when complete; a broken or cancelled transfer leaves nothing.
  The announced size (Content-Length) must fit into the free space of the data folder
  with a reserve of 512 MB, and no more bytes than announced are accepted.
- **Plain names only.** The name is one file name (no folders, no leading dot, no
  control characters, at most 200 bytes) of a format imgstow imports; others are
  refused (`unsupported`) and the client leaves them out with a notice. A name that is
  taken gets a number (`IMG_0001 (2).JPG`); no file is replaced (hard link, which fails
  when the name exists).
- **Cleanup.** The staging folder is removed when its import is finished, failed or
  discarded, and after 24 hours when no import was started (checked at start and every
  minute). `DELETE /uploads/{id}` removes it earlier unless its import is open. Only
  folders in imgstow's own upload folder are touched.
- **Web client.** The import wizard offers «Files from this computer» next to «A folder»,
  with a file chooser and a drop area; files dropped anywhere on the app window open
  the wizard with them. Progress shows files and bytes sent; cancel discards the upload.
- The desktop app and the server both enable uploads; a host without an upload folder
  answers `unsupported`.

## Alternatives considered

- **multipart/form-data**: needs a parser (new dependency) and mixes several files in
  one request, so one broken file fails all; one request per file is simpler to resume.
- **Copying directly into the managed folder**: would skip the preview, the duplicate
  check and the verified journal of ADR 0016.
- **Uploads in the browser's memory only**: large videos do not fit.

## Consequences

- The data volume needs room for one upload until its import is finished.
- A browser cannot report capture folders of a phone; files keep their names only.

# 0057 Share links

- Status: Accepted
- Date: 2026-12-21
- Requirements: IAM-01.4 (share links), SEC-01 (secrets, no leaks), PRIV (location only when chosen)
- Builds on: ADR 0054 (sessions), ADR 0055 (roles; the `share` right), ADR 0056 (personal marks)
- Owner decision (2026-12-21): share links in M5

## Context

Families send albums to people without an account (grandparents, friends). A link must:
- show only what was chosen;
- end by itself, and be revocable at once;
- not leak more than the pictures, such as file names, camera data, locations, other media or originals with their metadata;
- stay out of the logs of servers and proxies.

## Decision

**What a link is.** A link opens one album (not an album folder). It is made by a library administrator (the `share` right, ADR 0055), with:
- a validity of 1 to 365 days (default in the web: 30);
- whether visitors may save pictures (default: no);
- whether they see where media were taken (default: no).

There is no link until someone makes one. The token has 256 random bits. The catalog keeps only its SHA-256 (`share_links`, migration 0036). The token is shown once, when the link is made. At most 20 links per album. Making and revoking a link is audited, without the token.

**How it is opened.** The address carries the token only in the fragment (`/#share=<token>`). Browsers do not send the fragment, so it reaches neither server nor proxy logs.
- The page takes the token out of the address bar at once.
- The page sends the token in the body of `POST /api/v1/shared/session`. The server answers with the album and sets the cookie `imgstow_share`. The cookie is `HttpOnly`, `SameSite=Strict`, limited to `Path=/api/v1/shared`, and lasts until the link ends, at most 12 hours.
- Unknown, expired and revoked links all answer the same 404. Wrong tokens count against the same per-address limit as wrong passwords (429).

**What a visitor gets** (`/api/v1/shared/...`, with the cookie only; every request checks the link again, so revoking and expiry take effect at once):
- the album's name, its number of media and the end of the link;
- its media in album order, without the trash. Each medium shows only its id, kind, size, duration, capture day and edit token, plus its position if the link shows locations.
- File names, camera, lens, tags, ratings, other albums and storage are never sent.
- Thumbnails and previews are rendered without metadata (`[strip]`).
- Videos play from their converted preview (WebM, `-map_metadata -1`), converted on first request.
- With the download right, a picture is saved as the preview JPEG (at most 2048 pixels, no metadata).
- Originals never leave through a link: they can carry GPS and camera data in EXIF, and stripping it ourselves would be crypto-like hand work on file formats.

The share cookie opens nothing else, and a session cookie opens no shared route. The OpenAPI document declares a second scheme `share` for the visitor routes. The access-rule test (ADR 0055) applies to session routes only.

## Alternatives considered

- **Token in the URL path** (`/s/<token>`): simple, but the token would appear in access logs, proxy logs and the browser history.
- **Originals for download**: full quality, but they carry the location and camera metadata. A later step could offer a rendered full-size export without metadata (as the photo export already makes).
- **Links without expiry**: convenient, but links leak through forwarding. The longest validity is a year; a new link is quick to make.

## Consequences

- Tests (`crates/api/tests/access.rs`) check that:
  - only the album's media are reachable, and trashed ones not;
  - other media are not reachable by id;
  - downloads and locations come only when chosen;
  - revoking and expiry end an already opened visit;
  - cookies do not cross over;
  - wrong tokens are slowed down.
- E2E `20-share-links` shares, visits, saves and revokes.
- Before M5 step 5 the server answers only on loopback, so links are useful through a reverse proxy at most. Step 5 adds remote mode with TLS.
- Converting a shared video costs the server CPU once per video. A visitor can start it only for videos of the shared album.

# 0056 Personal stars and favourites

- Status: Accepted
- Date: 2026-12-21
- Requirements: IAM-01.4 (private and shared libraries, personal ratings), LIB-03.2 (rating, favourite, flag), MET-03 (XMP sidecars)
- Builds on: ADR 0055 (library roles)
- Owner decision (2026-12-21): personal marks only in the catalog; the XMP sidecar keeps the library's shared value, set by editors as before

## Context

Since ADR 0055, a library is private when it has one member and shared when it has several. Albums and smart albums belong to their library, so they are shared with its members.

In a shared library, people judge photos differently. Before this decision, stars, favourite and flag existed once per medium, in the catalog and in the XMP sidecar next to the file. The sidecar is how other programs (Lightroom, digiKam) see the marks; it can hold only one value.

## Decision

**Own marks per account** (`asset_marks`, migration 0035):
- On a server, each account has its own stars (0 to 5) and favourite per medium.
- Where an account has not marked a medium, it sees the library's shared marks.
- The timeline, the map, the favourites view, the rating filter and smart album rules use what the account sees. The SQL takes the account's row if there is one, else the shared value.

**Who sets what:**
- Every member, viewers too, sets their own stars and favourite. Viewers set nothing else, because the medium itself does not change. Nothing is published to others, and nothing about it is written to the audit log.
- Editors and administrators set their own marks and, as before, the shared marks. The shared marks raise the medium's revision, are published, and are written to the XMP sidecar.
- The flag (pick, reject), tags and albums stay shared; only editors change them.

**Sidecars, exports and imports use only the shared marks**, as before:
- the metadata export and applying an export;
- duplicate merging;
- Takeout and Apple favourites.

Own marks never leave the catalog.

**The desktop** has no accounts and works only with the shared marks.

## Alternatives considered

- **Personal favourite only:** smaller, but family members rate differently, and the spec asks for personal ratings.
- **Everything shared:** no personal ratings; it would not meet IAM-01.4.
- **Several values in the sidecar** (one per person): XMP has no standard field for that. Other programs would show none of them, and the sidecar would carry account names next to the files.

## Consequences

- A change by an editor sets both the own marks and the shared marks. Another member who has not marked the medium sees the editor's value; a member who has marked it keeps their own.
- Applying an export restores the shared marks. The account that applies it also drops its own marks of the media that get new ones, so it sees what it restored; other members keep theirs. Other operations on the shared marks (duplicate merging, imports) leave own marks as they are.
- A member's own marks stay when they leave a library. They are not visible without access and are removed with the account.
- The access tests now also check that a viewer's marks are invisible to others and do not change the medium (`stars_and_favourites_are_personal`).
- The tests from ADR 0055 call every route of a foreign library and find nothing: thumbnails, previews, video, search, EXIF details, downloads and exports, job progress and events. That covers the leak checks of M5 step 3. Thumbnail and preview caches are reached only through those routes.

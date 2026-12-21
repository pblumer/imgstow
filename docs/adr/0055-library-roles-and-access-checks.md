# 0055 Library roles and access checks

- Status: Accepted
- Date: 2026-12-21
- Requirements: IAM-01.3 (roles per library; enforcement on API, catalog and storage; IDOR/BOLA tests), DEP-02 (family server)
- Builds on: ADR 0054 (server accounts and sessions)

## Context

After M5 step 1 every account of the family server saw and changed every library. A family server needs libraries that only some people see, and people who may look without changing or deleting.

The API addresses most things by their own id (`/assets/{asset_id}`, `/jobs/{job_id}`, `/uploads/{upload_id}` …), not by the library. A check in each handler would be easy to forget in a new route; that is the classic IDOR/BOLA gap.

## Decision

**Members and roles.** A library has members (`library_members`, migration 0034), each with one role:

| Right | Viewer | Editor | Administrator |
|---|---|---|---|
| view, download (exports of media) | yes | yes | yes |
| import, create, change, delete into the trash | | yes | yes |
| share, purge for good, storage (folders, buckets, transfers, offline pins, scan rules, integrity checks), manage the library and its members | | | yes |

- Whoever creates a library becomes its administrator.
- The first server administrator takes over every library without members, so an existing single-user server keeps its libraries (ADR 0054 setup).
- One administrator always remains: the change that would remove the last one is refused in the same transaction (409).
- Members are added by user name and only if the account is enabled. A member can leave a library; removing others needs the administrator.
- Being a server administrator gives no right in a library. Accounts and libraries are separate: the server administrator manages accounts, not photos.

**One access check for every route.** A middleware inside the session check (`crates/api/src/authz.rs`) holds a table with one rule for each protected route (method and path pattern):
- `SignedIn`: the account itself, the library list (filtered to the account's libraries), creating a library, edit presets (they hold no media and belong to the server), media tool information;
- `ServerAdmin`: server-wide settings (map tiles);
- `In(right)`: a right in the library of the resource named in the path.

The middleware resolves the library from the path:
- `library_id` wins;
- otherwise the single id of an asset, album, smart album, job, import, export, transfer, upload, folder or edit variant, looked up in the catalog.

A library without membership answers 404 "not found or not visible to this account", the same as a library that does not exist, so ids of other libraries reveal nothing. A role without the right answers 403.

A route without a rule is refused (fail closed). A test checks both ways that every operation of the OpenAPI document has a rule and that every rule belongs to an operation.

**Ids in request bodies.** The path check does not see ids inside a body. Requests that name media or albums of a library refuse ids of another library (404) or treat them as missing, without effect:
- transfers, offline pins, photo and video exports, applying a preset check that every named medium belongs to the library;
- trash, restore, purge, album items and order, ratings and tags, duplicates already worked only within their library and report others as missing or unchanged;
- storage roots named in imports, uploads, transfers and albums named as parents are looked up within the library.

**Clients.** `Library` carries the account's `role`. The web shows it next to the library and hides what the role would be refused (import, folders, albums, editing, deleting); the server decides in any case. The settings get «People in this library».

The desktop and an access key act as `Actor::Local` with every right (IAM-01.1).

## Alternatives considered

- **Checks in each handler or application method.** Close to the data, but each new route needs its own, and a missing one is silent. The table with the coverage test makes a missing rule a test failure.
- **Scoping every catalog query by user.** The strongest isolation, but it touches every query of the catalog. It fits the cloud tenants of M6 (IAM-01.6) better than the family server. The library check before the handler plus the body checks give the same result for the family.
- **Server administrators see everything.** Simple, but it would mix running the server with reading family photos. Kept apart; an administrator who needs a library is added to it.

## Consequences

- A test runs every library route as a stranger (404 for all) and as viewer and editor (403 exactly where the role lacks the right): `crates/api/tests/access.rs`. Another sends ids of a foreign library in request bodies.
- A disabled account keeps its memberships; it cannot sign in. A disabled library administrator still counts as the administrator that must remain; another administrator can be added.
- Edit presets are shared by all accounts of the server.
- Events and jobs are per library, so the event stream needs the view right of its library.
- Private and shared libraries, personal ratings and shared albums follow in M5 step 3; share links in step 4.

# 0060 Several people at once

- Status: Accepted
- Date: 2026-12-21
- Requirements: DEP-02 (several users on one library, server coordinates all changes), API-02 (catalog changes as events), IAM-01.3 (roles)
- Builds on: ADR 0012 (revisions of media and conflicts), ADR 0013 and 0034 (albums, edits), ADR 0055 (roles), ADR 0056 (personal marks), the event stream of the library

## Context

Until now one person, or one person in several windows, changed a library at a time. On a family server:
- Anna, Ben and Cleo work in the same library at the same moment;
- the administrator changes roles while others are signed in;
- a member may be removed while their window is open.

Changes must reach the others, nobody's change may be lost silently, and a person must not hear of changes of a library they no longer belong to.

## Decision

**The catalog is the arbiter.**
- Every change of media names the revision the client saw. The catalog applies it in one transaction only if that revision is still current; otherwise it reports a conflict and leaves the medium as it is.
- Albums, smart albums, edits and presets carry revisions the same way.
- SQLite serialises writers, so of two changes from the same revision exactly one wins. The tests check this with simultaneous requests.

**Conflicts are shown, never resolved by guessing.** The client:
- tells the person that media changed elsewhere;
- reloads those media, so that their current state is visible;
- lets the person apply the change anyway, on top of the current revisions, or keep what is there.

**Events per library.** The library's event stream announces:
- `job`;
- `assets` (organisation changed);
- `albums`;
- `library`, which is new: settings, members or roles changed.

The client reloads what it shows. On `library` it reloads the libraries, so a new role applies at once.

Personal stars and favourites (ADR 0056) announce nothing: they change nobody else's view.

**Who hears.** Before every event the stream checks the session and the membership again. Signing out, an idle session, a disabled account or leaving the library ends the stream at the next event. A new stream of a former member is refused (404). When the browser cannot reconnect, the client reloads the libraries and moves to one that is still its own.

## Alternatives considered

- **Last write wins**: simple, but a change made at the same moment would disappear unnoticed.
- **Merging field by field** (Ben's flag and Anna's tag both kept): attractive, but it needs a rule per field and per kind of object. For now a conflict lists the media, and applying anyway is one click.
- **Ending streams at once when a member is removed** (a registry of open streams per user): faster, but more state. The next event of the library already ends the stream, and until then it carries nothing.
- **WebSockets**: two-way, but the stream is one-way and SSE reconnects by itself.

## Consequences

- Tests:
  - `crates/api/tests/together.rs`:
    - simultaneous changes from the same revision, where exactly one wins and the other gets a conflict, then succeeds on the current revision;
    - ten rounds of simultaneous ratings by two people on three photos, where each change is stored or reported;
    - three streams follow a change while a viewer's own stars stay private;
    - a role change reaches everyone as `library`;
    - a removed member's stream ends and a new one is refused.
  - E2E `22-together`: live update between two browsers, a conflict instead of an overwrite, and a role change followed at once.
- Changing a role sends `library` to everyone in the library, who then reload their list of libraries: a few small requests.

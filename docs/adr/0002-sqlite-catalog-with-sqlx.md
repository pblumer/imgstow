# 0002 SQLite catalog with sqlx runtime queries

- Status: Accepted
- Date: 2026-12-17
- Requirements: CAT-04, CAT-07, OPS-01.1

## Context

The catalog is the authoritative view of libraries, storage roots, assets, locations,
jobs and derivatives. Desktop and family server use SQLite on a local file system;
the cloud profile needs PostgreSQL later. The specification forbids SQLite files on
SMB/NFS and uncontrolled dual writes, and asks for explicit migrations.

## Decision

- `sqlx` 0.9 with the SQLite driver, **runtime-checked queries** (no compile-time
  `DATABASE_URL`, so a clean checkout builds offline). Every query is covered by
  catalog or integration tests instead.
- Embedded, numbered migrations in `migrations/sqlite/` (`sqlx::migrate!`), applied on
  open. Migrations are append-only; a released migration is never edited.
- `STRICT` tables with `CHECK` constraints for enums and ranges; IDs as UUIDv7 text;
  timestamps as RFC 3339 text; file modification times as integer nanoseconds.
- Connection settings: WAL, `foreign_keys=ON`, busy timeout, `trusted_schema=OFF`.
- The catalog refuses a data directory on a network file system (Linux:
  `/proc/self/mountinfo`; other platforms: not yet checked, recorded as a gap).
- Timeline paging is keyset-based on `(capture_sort DESC, id DESC)` with an index, so
  deep pages cost the same as the first.
- Backup via `VACUUM INTO` (consistent snapshot) and `PRAGMA integrity_check`.

## Alternatives considered

- Compile-time checked `query!` macros: better static checking, but require a database
  or committed offline data at build time and complicate the PostgreSQL parity later.
- An ORM (SeaORM, Diesel): more abstraction than the query set needs; Diesel's sync API
  does not fit the async ports.
- rusqlite: mature, but sync; sqlx covers SQLite and PostgreSQL with one API.

## Consequences

- SQL errors are found by tests, not by the compiler; the catalog test suite is
  therefore part of the gate.
- PostgreSQL support means a second migration set and adapter behind the same port,
  with parity tests (M6).
- Two processes on the same data directory are not yet prevented (open item).

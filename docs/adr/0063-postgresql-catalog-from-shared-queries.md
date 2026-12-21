# 0063 A PostgreSQL catalog from the same queries

- Status: Accepted
- Date: 2026-12-21
- Requirements: CAT-01 (catalog), DEP-04 (cloud-ready operation), IAM-01.6 (tenants, prepared)
- Builds on: ADR 0002 (SQLite catalog with sqlx runtime queries), ADR 0020 (text search), ADR 0061 (backups)

## Context

The cloud profile of M6 keeps each tenant's catalog in its own PostgreSQL database. The owner decided this on 2026-12-21 and asked for full parity with SQLite.

The catalog is about 230 methods of the repository port, backed by about 7,700 lines of runtime SQL in Rust. Most of that SQL is plain SQL that both databases understand. The differences are few but real:
- placeholders, `INSERT OR IGNORE` and the scalar `MAX(a, b)`;
- FTS5 for search;
- JSON functions;
- SQLite's loose typing (0/1 flags, `SUM` of integers);
- PRAGMAs and the snapshot file.

SQLite also lets one writer in at a time, and some transactions read and then write on that assumption.

## Decision

**One source, compiled for each database.** The query modules live in `crates/catalog/src/shared`. `src/sqlite` and `src/postgres` each include them as their own modules with concrete types:
- `Db`, `Pool`, `DbRow`, `Conn`;
- `DIALECT`;
- two SQL text macros, `greatest!` and `unindexed!`.

There are no generic bounds and no `Any` driver: each instance is plain sqlx code for its database. `SqliteCatalog` and `PostgresCatalog` are the two instances. Opening, locking, snapshots and checks stay per database.

**The shared SQL keeps to what both understand:**
- `$1` placeholders, which SQLite accepts as well;
- `INSERT … ON CONFLICT` instead of `INSERT OR IGNORE` and `INSERT OR REPLACE`;
- `IS [NOT] DISTINCT FROM`;
- `TRUE` and `FALSE` for flags;
- `CAST(SUM(…) AS BIGINT)` where PostgreSQL would answer with `numeric`;
- `HAVING` on expressions, not on aliases.

The rest is a small, named difference: `greatest!` and `unindexed!`, which is SQLite's unary plus. Where a query differs entirely, as the text search does, it branches on `DIALECT`.

**Own migrations with the same version numbers.** `migrations/postgres` starts with `0036_catalog.sql`, the SQLite schema as it stands after its migration 0036. Every later schema change adds a file with the same number to both sets. A test fails when their newest versions differ.

Type mapping:
- TEXT stays TEXT: ids, RFC 3339 timestamps, enumerations and JSON. The shared queries compare and sort these as strings.
- INTEGER becomes BIGINT. 0/1 flags become BOOLEAN; Rust binds and reads them as `bool` on both databases.
- REAL becomes DOUBLE PRECISION.
- SQLite row ids become identity columns.
- `json_valid` becomes `pg_input_is_valid(…, 'jsonb')`.
- SQLite's triggers become PL/pgSQL triggers: day counts and search documents.

**The database sorts by bytes.** Like SQLite, the database must use collation `C`. The keyset pagination over text depends on it. The catalog refuses a database with another collation and says how to create a suitable one. `postgres::create_database` creates suitable databases.

**One writer at a time.** Every write transaction (`write_tx`) first takes a transaction-level advisory lock. Write transactions therefore follow each other as on SQLite. Single statements outside a transaction stay atomic, as they are on SQLite.

**Search.** SQLite keeps its FTS5 trigram index. On PostgreSQL every search document gets a `norm` column: the text in lower case and without accents. A trigger fills it with `unaccent`, and a `pg_trgm` GIN index covers it. Every term is a substring match on `norm`. One small difference: SQLite does not strip accents from terms of one or two characters.

**Requirements on the server:**
- PostgreSQL 16 or newer, because of `pg_input_is_valid`.
- The extensions `pg_trgm` and `unaccent`. Both are "trusted", so the owner of the database may create them.

**Connection strings are secrets.** They may hold a password, so they are never logged and never part of an error message. Logs name the database only.

**Tests on both databases.** The catalog's test cases (`crates/catalog/tests/catalog/cases.rs`) run on SQLite and on PostgreSQL. On PostgreSQL every test gets a fresh database.
- `IMGSTOW_TEST_POSTGRES` names a throw-away server.
- `scripts/with-postgres.sh` starts one with the installed `pg_ctl`.
- Without the variable the PostgreSQL cases are skipped. `IMGSTOW_REQUIRE_POSTGRES=1` makes that a failure.
- CI runs the cases against a `postgres:16` service container with trust authentication, so no password exists.

## Alternatives considered

- **A separate PostgreSQL adapter crate.** This would mean a second copy of 7,700 lines, and every later feature would be written twice and would drift.
- **sqlx's `Any` driver.** It cannot read SQLite's 0/1 integers as `bool`, and it does not support `numeric`. It would also copy every row on the desktop, where the timeline budgets are tight.
- **Code generic over `sqlx::Database`.** Executor and encode bounds would be needed on every function, because Rust does not imply them from a trait. The code would become hard to read for little gain over compiling the same files twice.
- **An ORM** (Diesel, SeaORM). A new dependency and a rewrite of every query.

## Consequences

- One query change serves both databases. The catalog tests catch a query that only one of them understands.
- Clippy's `duplicate_mod` lint is allowed in the catalog crate, with the reason given there.
- Covered on PostgreSQL so far (M6 step 2): the cases of the catalog tests. These are libraries, folders, media, scans, jobs, tags, albums, smart albums, trash, search and edit history.
- Left for M6 step 3 (parity), with the API and browser tests on PostgreSQL to find them:
  - queries that still use SQLite's JSON functions (`json_each`, `json_group_array`);
  - `GROUP_CONCAT`;
  - the map grid's `CAST(… AS INTEGER)`, which truncates on SQLite and rounds on PostgreSQL;
  - sums of BIGINT columns;
  - backups with `pg_dump`. Until then a backup of a PostgreSQL catalog is refused plainly.
- The server cannot be configured for PostgreSQL yet. That comes with tenants (M6 step 4).
- Update (M6 step 3a): the query gaps above are closed. Two more SQL text macros cover them: `json_texts!` and `json_array_agg!`, plus `distinct_ids!` and `json_object!`. The API and integration suites now open their catalog through `imgstow_catalog::testing::open`. With `IMGSTOW_TEST_CATALOG=postgres` they run on PostgreSQL, and CI runs them a second time that way. Backups with `pg_dump` remain open.
- Update (M6 step 3b): the server runs on PostgreSQL. The address comes from `IMGSTOW_DATABASE_URL`. It is read only from the environment, because a password on the command line is visible to other users. `imgstow-server create-database` creates the database sorted by bytes. Further points:
  - A session-level advisory lock and the lock of the data directory keep a second server away. That server would recover jobs the first is still running.
  - Backups:
    - A backup is a `pg_dump` archive (`catalog.pgdump`, custom format, without the session rows). The manifest counts its rows in the same exported snapshot.
    - `pg_dump` and `pg_restore` get the connection through `PG*` environment variables, the password in `PGPASSWORD`. `PGPASSFILE` and `PGSERVICE` are cleared so that nothing else is picked up.
    - A restore runs `pg_restore --single-transaction` into a database without tables, then ends the sessions and compares the rows.
  - The browser E2E suite runs a second time in CI with every catalog in PostgreSQL (`IMGSTOW_E2E_POSTGRES`).

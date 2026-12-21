# 0054 Server accounts and sessions

- Status: Accepted
- Date: 2026-12-21
- Requirements: IAM-01.2 (accounts, revocable sessions, one-time administrator onboarding, no default passwords), IAM-01.5 (established libraries, modern password hashing, session rotation, cookie and CSRF protection, rate limits), DEP-02 (family server)
- Builds on: ADR 0006 (local API security: cookie, CSRF header, Host and Origin checks)
- Owner decision (2026-12-21): local accounts now, OIDC later

## Context

Until M4 the headless server signed in like the desktop:
- one random access key per start, printed as a link;
- whoever had the key had everything.

A family server needs one account per person (M5 gate: two or more users at the same time). It also needs a way to end a session on a lost device, and a first administrator without a default password.

The desktop stays a single-user app without accounts (IAM-01.1): the operating system user controls access.

## Decision

**Two sign-in methods, chosen by the host.**
- The desktop keeps the access key (ADR 0006).
- The server always uses accounts.
- The API tells the client which method applies (`GET /api/v1/session`: `method`, `setup_required`, `user`). The same web UI therefore shows the right form.

**Accounts** live in the catalog (`users`, migration 0033):
- a user name, unique without regard to case; letters, digits and `. _ - @`;
- a display name;
- an administrator flag and a disabled time;
- a revision for concurrent changes.

**Passwords**
- They are hashed with Argon2id using the RustCrypto `argon2` crate. The default parameters are those OWASP recommends: 19 MiB, 2 passes, 1 lane.
- They are stored as PHC strings. A plain-text password is never stored or logged.
- The rules are lengths only, as NIST SP 800-63B recommends: 10 to 256 characters, no composition rules.
- Hashing runs on the blocking pool, at most four at a time, so a flood of sign-ins cannot exhaust memory.
- A sign-in to an account that does not exist checks a dummy hash, so it takes as long as a wrong password. The reply is the same for both.

**Sessions**
- A session is a random 256-bit token, sent once as the cookie: `HttpOnly`, `SameSite=Strict`, `Path=/`, `Max-Age` of the absolute lifetime.
- The catalog keeps only its SHA-256 (`user_sessions`). A copy or backup of the catalog therefore signs nobody in.
- A session ends after 7 days without use and 30 days after sign-in. The time of last use is written at most once a minute.
- Signing in always makes a new token. A session the browser still had ends (rotation).
- An account keeps at most 20 sessions; the oldest end first.
- Sessions end:
  - on sign-out;
  - when their user ends them from the session list;
  - when the user changes the password (all others end);
  - when an administrator resets the password, disables the account, or signs it out everywhere.
- Every request checks the session in the catalog, so an ended session is refused at once. The job event stream checks it before every event.

**First administrator**
- While the server has no account, it creates a one-time setup token:
  - by default it generates one;
  - `IMGSTOW_SETUP_TOKEN` can set it instead (at least 32 characters).
- It prints a link with the token in the URL fragment, like the access key link. The web UI removes the token from the address bar at once.
- `POST /api/v1/setup` creates the first administrator only:
  - with the right token, compared in constant time;
  - while no account exists, checked in the same transaction as the insert, so two attempts at once cannot both succeed.
- After that the token is gone. The setup answers 409, and a restarted server prints no link.
- There are no default passwords.

**Administrators**
- They create accounts, name and rename them, grant and remove the administrator flag, disable and enable accounts, set a new password, and sign accounts out everywhere (`/api/v1/users`).
- One enabled administrator always remains: the change that would remove the last one is refused in the same transaction.
- Other accounts get 403 on these routes.
- Every account change is written to the audit log, without passwords or hashes.

**Limits on failed attempts** (sign-in, setup, password change):
- 20 failures per address in 5 minutes;
- 10 failures per account in 15 minutes.
- Then the server answers 429 until the window passes. In memory, at most 10'000 keys.
- Because the account limit lets anyone lock an account for 15 minutes, the address limit stays the first line. The lockout is short and documented.
- Behind a reverse proxy the address is the proxy's until M5 step 5 adds trusted forwarding headers.

The existing guards stay for both methods (ADR 0006):
- the Host allow-list;
- the `X-Imgstow-Request` header on changes;
- the Origin check and the security headers.

The server still listens on loopback only; remote access with TLS follows in M5 step 5. `IMGSTOW_ACCESS_KEY` is ignored by the server, with a warning.

**Not yet:** roles per library and private libraries come in M5 steps 2 and 3. Until then every account sees every library of the server. This is not released and is closed before the M5 gate.

## Alternatives considered

- **`axum-login` or `tower-sessions`.** Extra layers for a small amount of code. They also keep sessions in their own stores, while the catalog already holds every durable state and its backup. The hashing itself uses the established `argon2` crate; nothing cryptographic is written here.
- **bcrypt or scrypt.** Argon2id is the current OWASP first choice and memory-hard.
- **Signed (stateless) session tokens.** They cannot be ended before they expire. Revocation is a requirement.
- **A default administrator password or a first-come setup without a token.** Whoever reaches a fresh server first would own it.
- **Keeping the access key next to accounts on the server.** It would be a second, shared way in that bypasses accounts and revocation.
- **OIDC now.** Optional in the specification; deferred by owner decision. The account table can later link an external identity.

## Consequences

- The web UI has a setup page, a sign-in page with user name and password, an «Account» section (password, sessions) and, for administrators, «Accounts».
- The E2E support creates the administrator through the setup link. Spec `19-accounts` covers a second account end to end.
- A session check is a catalog query per request: one indexed lookup, cheap next to the work of the request.
- Debug builds compile `argon2` and `blake2` optimised; otherwise every test sign-in would take seconds.
- Residual risks:
  - an attacker can lock a known account for 15 minutes;
  - sessions do not survive a lost catalog;
  - there is no second factor yet.

//! Server accounts and sessions (IAM-01.2, IAM-01.5, ADR 0054).
//!
//! The headless server signs people in with an account; the desktop keeps its
//! account-free single-user mode (IAM-01.1) and never uses this module.
//!
//! - Passwords are hashed with Argon2id (RustCrypto `argon2`, its default
//!   parameters as OWASP recommends them) and never stored or logged in
//!   plain text. Hashing runs on the blocking pool, a few at a time.
//! - A session is a random 256-bit token handed to the browser once; the
//!   catalog keeps only its SHA-256. Sessions end after a time without use
//!   and after an absolute lifetime, and can be ended by their user and by
//!   an administrator. Signing in always makes a new token (rotation).
//! - The first administrator is created once, with a one-time setup token the
//!   host prints; there are no default passwords.
//! - Failed sign-ins take as long whether or not the account exists.

use std::sync::OnceLock;

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use imgstow_domain::{SessionId, UserId};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime};
use tokio::sync::Semaphore;
use utoipa::ToSchema;

use crate::error::{AppError, AppResult};
use crate::service::App;

/// Fewest characters of a password.
pub const MIN_PASSWORD_CHARS: usize = 10;
/// Most characters of a password (hashing time stays bounded).
pub const MAX_PASSWORD_CHARS: usize = 256;
/// Most characters of a user name.
pub const MAX_USERNAME_CHARS: usize = 64;
/// Most characters of a display name.
pub const MAX_DISPLAY_NAME_CHARS: usize = 80;
/// Sessions one account may have; signing in ends the oldest beyond this.
pub const MAX_SESSIONS_PER_USER: usize = 20;
/// Most accounts on one server.
pub const MAX_USERS: u64 = 1000;
/// Most characters kept of the client description of a session.
const MAX_CLIENT_CHARS: usize = 120;
/// The time of last use is written at most this often.
const TOUCH_INTERVAL: Duration = Duration::seconds(60);

/// Password hashes computed at the same time (each takes about 19 MiB).
static HASHING: Semaphore = Semaphore::const_new(4);

/// How long sessions last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionPolicy {
    /// A session ends after this long without use.
    pub idle: Duration,
    /// A session ends this long after sign-in, used or not.
    pub absolute: Duration,
}

impl Default for SessionPolicy {
    fn default() -> Self {
        Self {
            idle: Duration::days(7),
            absolute: Duration::days(30),
        }
    }
}

/// Who is asking: the local user of the desktop, or a server account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Actor {
    /// The desktop's single user (no accounts, the OS user controls access).
    Local,
    /// A signed-in account of the server.
    User { id: UserId, admin: bool },
}

impl Actor {
    /// Fails unless the actor administers the server.
    pub fn require_admin(self) -> AppResult<()> {
        match self {
            Self::User { admin: true, .. } => Ok(()),
            Self::User { .. } => Err(AppError::Forbidden("only administrators manage accounts".into())),
            Self::Local => Err(AppError::Forbidden("accounts exist only on a server".into())),
        }
    }

    pub fn user(self) -> AppResult<UserId> {
        match self {
            Self::User { id, .. } => Ok(id),
            Self::Local => Err(AppError::Forbidden("accounts exist only on a server".into())),
        }
    }
}

/// An account as shown to its user and to administrators.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct User {
    pub id: UserId,
    /// The name to sign in with.
    pub username: String,
    pub display_name: String,
    /// Administrators manage accounts (and, from M5 step 2, libraries).
    pub is_admin: bool,
    /// Disabled accounts cannot sign in and have no sessions.
    pub disabled: bool,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    /// For optimistic concurrency of changes.
    pub revision: u64,
}

/// An account with what only the catalog and this module see.
#[derive(Debug, Clone)]
pub struct UserRecord {
    pub user: User,
    /// Argon2id PHC string.
    pub password_hash: String,
    pub password_changed_at: OffsetDateTime,
}

/// A new account as the catalog stores it.
#[derive(Debug, Clone)]
pub struct NewUserRecord {
    pub id: UserId,
    pub username: String,
    pub display_name: String,
    pub password_hash: String,
    pub is_admin: bool,
    pub created_at: OffsetDateTime,
}

/// A session as the catalog stores it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRecord {
    pub id: SessionId,
    pub user_id: UserId,
    pub created_at: OffsetDateTime,
    pub last_seen_at: OffsetDateTime,
    pub expires_at: OffsetDateTime,
    /// What signed in, e.g. the browser's name; for the session list only.
    pub client: String,
}

/// A session as its user sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SessionInfo {
    pub id: SessionId,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub last_seen_at: OffsetDateTime,
    /// The latest time the session can last to, if it keeps being used.
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub expires_at: OffsetDateTime,
    pub client: String,
    /// The session of this request.
    pub current: bool,
}

/// A new account (setup or by an administrator).
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct NewAccount {
    pub username: String,
    pub display_name: String,
    pub password: String,
    /// Ignored for the first administrator, who always is one.
    #[serde(default)]
    pub is_admin: bool,
}

/// Changes of an account by an administrator.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
pub struct UserChanges {
    /// The revision the change is based on.
    pub revision: u64,
    pub display_name: Option<String>,
    pub is_admin: Option<bool>,
    /// Disabling ends every session of the account.
    pub disabled: Option<bool>,
}

/// The catalog's part of a change, after validation.
#[derive(Debug, Clone, Default)]
pub struct UserUpdate {
    pub display_name: Option<String>,
    pub is_admin: Option<bool>,
    pub disabled_at: Option<Option<OffsetDateTime>>,
}

/// A new session: the token goes to the client once and is not kept.
#[derive(Debug, Clone)]
pub struct SignedIn {
    pub user: User,
    pub session: SessionId,
    pub token: String,
}

/// SHA-256 of a session token, as the catalog keeps it.
pub fn token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

pub(crate) fn new_token() -> String {
    let mut bytes = [0u8; 32];
    rand::fill(&mut bytes);
    hex::encode(bytes)
}

/// The key a user name is unique by (case does not matter).
pub fn username_key(username: &str) -> String {
    username.trim().to_ascii_lowercase()
}

fn check_username(username: &str) -> AppResult<String> {
    let name = username.trim();
    let valid = !name.is_empty()
        && name.chars().count() <= MAX_USERNAME_CHARS
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '@'));
    if valid {
        Ok(name.to_owned())
    } else {
        Err(AppError::InvalidInput(format!(
            "a user name has 1 to {MAX_USERNAME_CHARS} letters, digits or . _ - @"
        )))
    }
}

fn check_display_name(name: &str) -> AppResult<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_DISPLAY_NAME_CHARS || name.chars().any(char::is_control) {
        return Err(AppError::InvalidInput(format!(
            "a display name has 1 to {MAX_DISPLAY_NAME_CHARS} characters"
        )));
    }
    Ok(name.to_owned())
}

/// Length rules only, as NIST SP 800-63B recommends; no composition rules.
pub fn check_password(password: &str) -> AppResult<()> {
    let chars = password.chars().count();
    if !(MIN_PASSWORD_CHARS..=MAX_PASSWORD_CHARS).contains(&chars) {
        return Err(AppError::InvalidInput(format!(
            "a password has {MIN_PASSWORD_CHARS} to {MAX_PASSWORD_CHARS} characters"
        )));
    }
    Ok(())
}

fn client_label(client: &str) -> String {
    client
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_CLIENT_CHARS)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Hashes a password with Argon2id and a random salt.
pub async fn hash_password(password: &str) -> AppResult<String> {
    let password = password.to_owned();
    let _permit = HASHING.acquire().await.map_err(AppError::internal)?;
    tokio::task::spawn_blocking(move || {
        Argon2::default()
            .hash_password(password.as_bytes())
            .map(|h| h.to_string())
            .map_err(|e| AppError::Internal(format!("password hashing failed: {e}")))
    })
    .await
    .map_err(AppError::internal)?
}

/// Checks a password against a stored hash. An unreadable hash never matches.
pub async fn verify_password(password: &str, hash: &str) -> AppResult<bool> {
    let password = password.to_owned();
    let hash = hash.to_owned();
    let _permit = HASHING.acquire().await.map_err(AppError::internal)?;
    tokio::task::spawn_blocking(move || {
        PasswordHash::new(&hash)
            .is_ok_and(|parsed| Argon2::default().verify_password(password.as_bytes(), &parsed).is_ok())
    })
    .await
    .map_err(AppError::internal)
}

/// A hash no password matches, checked when an account does not exist, so a
/// failed sign-in takes as long either way.
async fn dummy_hash() -> AppResult<&'static str> {
    static DUMMY: OnceLock<String> = OnceLock::new();
    if let Some(hash) = DUMMY.get() {
        return Ok(hash);
    }
    let hash = hash_password(&new_token()).await?;
    Ok(DUMMY.get_or_init(|| hash))
}

fn session_info(record: SessionRecord, policy: SessionPolicy, current: Option<SessionId>) -> SessionInfo {
    SessionInfo {
        id: record.id,
        created_at: record.created_at,
        last_seen_at: record.last_seen_at,
        expires_at: record.expires_at.min(record.last_seen_at + policy.idle),
        client: record.client,
        current: current == Some(record.id),
    }
}

fn is_live(record: &SessionRecord, policy: SessionPolicy, now: OffsetDateTime) -> bool {
    now < record.expires_at && now < record.last_seen_at + policy.idle
}

impl App {
    /// Whether the server has no account yet (the first administrator is
    /// then created with the setup token).
    pub async fn accounts_need_setup(&self) -> AppResult<bool> {
        Ok(self.inner.catalog.count_users().await? == 0)
    }

    /// Creates the first administrator and signs them in. Fails with a
    /// conflict once any account exists, also when two try at once.
    pub async fn set_up_first_admin(
        &self,
        account: NewAccount,
        client: &str,
        policy: SessionPolicy,
    ) -> AppResult<SignedIn> {
        let user = self.add_user(account, true, true).await?;
        // A server used before accounts existed: its libraries become theirs.
        let adopted = self
            .inner
            .catalog
            .adopt_libraries(user.id, OffsetDateTime::now_utc())
            .await?;
        if adopted > 0 {
            tracing::info!(
                libraries = adopted,
                "existing libraries given to the first administrator"
            );
        }
        self.inner
            .catalog
            .append_audit(
                "accounts.setup",
                &user.id.to_string(),
                json!({ "username": user.username }),
            )
            .await?;
        tracing::info!(user = %user.id, "first administrator created");
        self.open_session(user, client, policy).await
    }

    async fn add_user(&self, account: NewAccount, admin: bool, first: bool) -> AppResult<User> {
        let username = check_username(&account.username)?;
        let display_name = check_display_name(&account.display_name)?;
        check_password(&account.password)?;
        if self.inner.catalog.count_users().await? >= MAX_USERS {
            return Err(AppError::Conflict(format!("a server has at most {MAX_USERS} accounts")));
        }
        let password_hash = hash_password(&account.password).await?;
        self.inner
            .catalog
            .create_user(
                &NewUserRecord {
                    id: UserId::new(),
                    username,
                    display_name,
                    password_hash,
                    is_admin: admin,
                    created_at: OffsetDateTime::now_utc(),
                },
                first,
            )
            .await
    }

    async fn open_session(&self, user: User, client: &str, policy: SessionPolicy) -> AppResult<SignedIn> {
        let now = OffsetDateTime::now_utc();
        let token = new_token();
        let record = SessionRecord {
            id: SessionId::new(),
            user_id: user.id,
            created_at: now,
            last_seen_at: now,
            expires_at: now + policy.absolute,
            client: client_label(client),
        };
        self.inner
            .catalog
            .create_session(&record, &token_hash(&token), MAX_SESSIONS_PER_USER)
            .await?;
        Ok(SignedIn {
            user,
            session: record.id,
            token,
        })
    }

    /// Signs in with a user name and password. `None` when they do not match
    /// an enabled account; the caller says only that sign-in failed.
    pub async fn sign_in(
        &self,
        username: &str,
        password: &str,
        client: &str,
        policy: SessionPolicy,
    ) -> AppResult<Option<SignedIn>> {
        let too_long = password.chars().count() > MAX_PASSWORD_CHARS;
        let record = self.inner.catalog.user_record_by_name(&username_key(username)).await?;
        let hash = match &record {
            Some(r) if !too_long => r.password_hash.clone(),
            _ => dummy_hash().await?.to_owned(),
        };
        let matches = verify_password(if too_long { "" } else { password }, &hash).await?;
        let Some(record) = record.filter(|r| matches && !too_long && !r.user.disabled) else {
            tracing::warn!("sign-in failed");
            return Ok(None);
        };
        tracing::info!(user = %record.user.id, "signed in");
        self.open_session(record.user, client, policy).await.map(Some)
    }

    /// The account and session of a token, if the session is still valid.
    /// Extends the session's idle time (written at most once a minute).
    pub async fn authenticate(&self, token: &str, policy: SessionPolicy) -> AppResult<Option<(User, SessionId)>> {
        let Some((session, user)) = self.inner.catalog.session_by_token(&token_hash(token)).await? else {
            return Ok(None);
        };
        let now = OffsetDateTime::now_utc();
        if !is_live(&session, policy, now) || user.user.disabled {
            self.inner.catalog.delete_session(session.id).await?;
            return Ok(None);
        }
        if now - session.last_seen_at >= TOUCH_INTERVAL {
            self.inner.catalog.touch_session(session.id, now).await?;
        }
        Ok(Some((user.user, session.id)))
    }

    /// Ends the session of a token, if there is one.
    pub async fn sign_out(&self, token: &str) -> AppResult<()> {
        if let Some((session, _)) = self.inner.catalog.session_by_token(&token_hash(token)).await? {
            self.inner.catalog.delete_session(session.id).await?;
        }
        Ok(())
    }

    /// The account of the actor.
    pub async fn account(&self, actor: Actor) -> AppResult<User> {
        let id = actor.user()?;
        Ok(self.user_record(id).await?.user)
    }

    async fn user_record(&self, id: UserId) -> AppResult<UserRecord> {
        self.inner
            .catalog
            .user_record(id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("account {id}")))
    }

    /// Changes the actor's own password; every other session of the account
    /// ends, the current one stays.
    pub async fn change_password(
        &self,
        actor: Actor,
        current_session: SessionId,
        current: &str,
        new: &str,
    ) -> AppResult<()> {
        let id = actor.user()?;
        check_password(new)?;
        let record = self.user_record(id).await?;
        if current.chars().count() > MAX_PASSWORD_CHARS || !verify_password(current, &record.password_hash).await? {
            return Err(AppError::Forbidden("the current password is not right".into()));
        }
        let hash = hash_password(new).await?;
        self.inner
            .catalog
            .set_password(id, &hash, Some(current_session))
            .await?;
        self.inner
            .catalog
            .append_audit("accounts.password", &id.to_string(), json!({ "by": "self" }))
            .await?;
        Ok(())
    }

    /// The actor's sessions, newest first.
    pub async fn account_sessions(
        &self,
        actor: Actor,
        current: Option<SessionId>,
        policy: SessionPolicy,
    ) -> AppResult<Vec<SessionInfo>> {
        let id = actor.user()?;
        let now = OffsetDateTime::now_utc();
        let mut sessions: Vec<SessionInfo> = self
            .inner
            .catalog
            .list_sessions(id)
            .await?
            .into_iter()
            .filter(|s| is_live(s, policy, now))
            .map(|s| session_info(s, policy, current))
            .collect();
        sessions.sort_by_key(|s| std::cmp::Reverse(s.last_seen_at));
        Ok(sessions)
    }

    /// Ends one of the actor's own sessions.
    pub async fn revoke_session(&self, actor: Actor, session: SessionId) -> AppResult<()> {
        let id = actor.user()?;
        let owned = self
            .inner
            .catalog
            .list_sessions(id)
            .await?
            .iter()
            .any(|s| s.id == session);
        if !owned {
            return Err(AppError::NotFound(format!("session {session}")));
        }
        self.inner.catalog.delete_session(session).await
    }

    /// Every account (administrators only).
    pub async fn list_users(&self, actor: Actor) -> AppResult<Vec<User>> {
        actor.require_admin()?;
        self.inner.catalog.list_users().await
    }

    /// Creates an account (administrators only).
    pub async fn create_user(&self, actor: Actor, account: NewAccount) -> AppResult<User> {
        actor.require_admin()?;
        let admin = account.is_admin;
        let user = self.add_user(account, admin, false).await?;
        self.inner
            .catalog
            .append_audit(
                "accounts.create",
                &user.id.to_string(),
                json!({ "username": user.username, "admin": user.is_admin, "by": actor.user()?.to_string() }),
            )
            .await?;
        Ok(user)
    }

    /// Changes an account (administrators only). There is always an enabled
    /// administrator left; disabling ends the account's sessions.
    pub async fn update_user(&self, actor: Actor, id: UserId, changes: UserChanges) -> AppResult<User> {
        actor.require_admin()?;
        let update = UserUpdate {
            display_name: changes.display_name.as_deref().map(check_display_name).transpose()?,
            is_admin: changes.is_admin,
            disabled_at: changes.disabled.map(|d| d.then(OffsetDateTime::now_utc)),
        };
        let user = self.inner.catalog.update_user(id, changes.revision, &update).await?;
        self.inner
            .catalog
            .append_audit(
                "accounts.update",
                &id.to_string(),
                json!({
                    "admin": changes.is_admin,
                    "disabled": changes.disabled,
                    "renamed": changes.display_name.is_some(),
                    "by": actor.user()?.to_string(),
                }),
            )
            .await?;
        Ok(user)
    }

    /// Sets a new password for an account (administrators only, for a
    /// forgotten one). Every session of the account ends.
    pub async fn reset_password(&self, actor: Actor, id: UserId, password: &str) -> AppResult<()> {
        actor.require_admin()?;
        check_password(password)?;
        self.user_record(id).await?;
        let hash = hash_password(password).await?;
        self.inner.catalog.set_password(id, &hash, None).await?;
        self.inner
            .catalog
            .append_audit(
                "accounts.password",
                &id.to_string(),
                json!({ "by": actor.user()?.to_string() }),
            )
            .await?;
        Ok(())
    }

    /// Ends every session of an account (administrators only).
    pub async fn revoke_user_sessions(&self, actor: Actor, id: UserId) -> AppResult<u64> {
        actor.require_admin()?;
        self.user_record(id).await?;
        let ended = self.inner.catalog.delete_sessions_of(id, None).await?;
        self.inner
            .catalog
            .append_audit(
                "accounts.sessions_revoked",
                &id.to_string(),
                json!({ "count": ended, "by": actor.user()?.to_string() }),
            )
            .await?;
        Ok(ended)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_passwords_are_checked() {
        assert_eq!(check_username(" Anna.M ").unwrap(), "Anna.M");
        assert!(check_username("").is_err());
        assert!(check_username("a b").is_err());
        assert!(check_username(&"a".repeat(65)).is_err());
        assert_eq!(username_key(" Anna.M "), "anna.m");
        assert!(check_display_name("Anna Müller").is_ok());
        assert!(check_display_name(" ").is_err());
        assert!(check_display_name("a\nb").is_err());
        assert!(check_password("short").is_err());
        assert!(check_password("long enough pass").is_ok());
        assert!(check_password(&"x".repeat(257)).is_err());
        assert_eq!(client_label("Firefox\n on Linux"), "Firefox on Linux");
    }

    #[tokio::test]
    async fn hashes_verify_only_their_password() {
        let hash = hash_password("correct horse battery").await.unwrap();
        assert!(hash.starts_with("$argon2id$"), "{hash}");
        assert!(verify_password("correct horse battery", &hash).await.unwrap());
        assert!(!verify_password("correct horse batterY", &hash).await.unwrap());
        assert!(!verify_password("correct horse battery", "not a hash").await.unwrap());
        assert_ne!(hash, hash_password("correct horse battery").await.unwrap(), "salted");
    }

    #[test]
    fn sessions_end_when_idle_or_old() {
        let policy = SessionPolicy {
            idle: Duration::hours(1),
            absolute: Duration::hours(10),
        };
        let start = OffsetDateTime::now_utc();
        let session = SessionRecord {
            id: SessionId::new(),
            user_id: UserId::new(),
            created_at: start,
            last_seen_at: start,
            expires_at: start + policy.absolute,
            client: String::new(),
        };
        assert!(is_live(&session, policy, start + Duration::minutes(59)));
        assert!(!is_live(&session, policy, start + Duration::minutes(61)));
        let used = SessionRecord {
            last_seen_at: start + Duration::hours(9) + Duration::minutes(30),
            ..session
        };
        assert!(is_live(
            &used,
            policy,
            start + Duration::hours(9) + Duration::minutes(50)
        ));
        assert!(!is_live(&used, policy, start + Duration::hours(10)));
    }
}

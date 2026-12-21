//! Sign-in, the first administrator, the own account and account management
//! (IAM-01.2, IAM-01.5, ADR 0054). The desktop signs in with its access key;
//! the server with accounts.

use crate::ApiState;
use crate::error::{ApiError, ApiJson, ApiPath, ApiResult, ErrorBody};
use crate::security::{ClientAddr, Identity, LoginError, session_token};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use imgstow_application::accounts::{NewAccount, SessionInfo, User, UserChanges};
use imgstow_domain::{SessionId, UserId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// How this host signs people in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SignInMethod {
    /// The desktop's access key.
    AccessKey,
    /// Accounts with user name and password (server).
    Accounts,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SessionState {
    pub authenticated: bool,
    pub method: SignInMethod,
    /// The server has no account yet: the first administrator is created
    /// with the setup token the server printed.
    pub setup_required: bool,
    /// The signed-in account (accounts only).
    pub user: Option<User>,
}

/// Whether the request carries a valid session, and how to sign in.
#[utoipa::path(get, path = "/api/v1/session", tag = "session",
    responses((status = 200, body = SessionState)))]
pub async fn session_state(State(state): State<ApiState>, headers: HeaderMap) -> ApiResult<Json<SessionState>> {
    let identity = match session_token(&headers) {
        Some(token) => state.sessions.identify(&token).await?,
        None => None,
    };
    let accounts = state.sessions.accounts().is_some();
    let setup_required = accounts && state.app.accounts_need_setup().await?;
    Ok(Json(SessionState {
        authenticated: identity.is_some(),
        method: if accounts {
            SignInMethod::Accounts
        } else {
            SignInMethod::AccessKey
        },
        setup_required,
        user: identity.and_then(|i| i.user),
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LoginRequest {
    /// The access key handed over by the desktop host (access key only).
    #[serde(default)]
    pub access_key: Option<String>,
    /// User name and password (accounts only).
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
}

fn too_many() -> ApiError {
    ApiError::new(
        StatusCode::TOO_MANY_REQUESTS,
        "too_many_requests",
        "too many failed sign-in attempts; wait a few minutes",
    )
}

fn client(headers: &HeaderMap) -> String {
    headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(describe_agent)
        .unwrap_or_default()
}

/// A short description of a browser for the session list, e.g. "Firefox on Linux".
fn describe_agent(agent: &str) -> String {
    let browser = [
        ("Edg/", "Edge"),
        ("OPR/", "Opera"),
        ("Firefox/", "Firefox"),
        ("Chrome/", "Chrome"),
        ("Safari/", "Safari"),
        ("imgstow", "imgstow"),
    ]
    .iter()
    .find(|(needle, _)| agent.contains(needle))
    .map(|(_, name)| *name);
    let system = [
        ("Android", "Android"),
        ("iPhone", "iOS"),
        ("iPad", "iPadOS"),
        ("Windows", "Windows"),
        ("Mac OS X", "macOS"),
        ("Linux", "Linux"),
    ]
    .iter()
    .find(|(needle, _)| agent.contains(needle))
    .map(|(_, name)| *name);
    match (browser, system) {
        (Some(b), Some(s)) => format!("{b} on {s}"),
        (Some(b), None) => b.to_owned(),
        (None, Some(s)) => s.to_owned(),
        (None, None) => "Other client".to_owned(),
    }
}

fn signed_in(state: &ApiState, status: StatusCode, token: &str, body: Option<User>) -> Response {
    let mut response = match body {
        Some(user) => (status, Json(user)).into_response(),
        None => status.into_response(),
    };
    response
        .headers_mut()
        .insert(header::SET_COOKIE, state.sessions.session_cookie(token));
    response
}

/// Signs in: with the access key (desktop) or a user name and password
/// (server). Sets the session cookie (`HttpOnly`, `SameSite=Strict`).
#[utoipa::path(post, path = "/api/v1/session", tag = "session",
    request_body = LoginRequest,
    responses(
        (status = 204, description = "Signed in; the session cookie is set"),
        (status = 401, body = ErrorBody, description = "Wrong access key, user name or password"),
        (status = 429, body = ErrorBody, description = "Too many failed attempts"),
    ))]
pub async fn login(
    State(state): State<ApiState>,
    addr: ClientAddr,
    headers: HeaderMap,
    ApiJson(body): ApiJson<LoginRequest>,
) -> ApiResult<Response> {
    let Some(policy) = state.sessions.accounts() else {
        return match state.sessions.login(body.access_key.as_deref().unwrap_or_default()) {
            Ok(token) => {
                tracing::info!("session created");
                Ok(signed_in(&state, StatusCode::NO_CONTENT, &token, None))
            }
            Err(LoginError::InvalidKey) => {
                tracing::warn!("sign-in with a wrong access key");
                Err(ApiError::new(
                    StatusCode::UNAUTHORIZED,
                    "unauthenticated",
                    "the access key is not valid",
                ))
            }
            Err(LoginError::TooManyAttempts) => Err(too_many()),
        };
    };
    let (Some(username), Some(password)) = (body.username, body.password) else {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "sign in with a user name and password",
        ));
    };
    let address = addr.key();
    let account = imgstow_application::accounts::username_key(&username);
    if state.sessions.throttled(&address, Some(&account)) {
        return Err(too_many());
    }
    match state
        .app
        .sign_in(&username, &password, &client(&headers), policy)
        .await?
    {
        Some(signed) => {
            // A previous session of this browser ends (rotation).
            if let Some(old) = session_token(&headers) {
                state.app.sign_out(&old).await?;
            }
            Ok(signed_in(&state, StatusCode::NO_CONTENT, &signed.token, None))
        }
        None => {
            state.sessions.record_failure(&address, Some(&account));
            Err(ApiError::new(
                StatusCode::UNAUTHORIZED,
                "unauthenticated",
                "the user name or password is not right",
            ))
        }
    }
}

/// Ends the current session.
#[utoipa::path(delete, path = "/api/v1/session", tag = "session",
    responses((status = 204, description = "Signed out")))]
pub async fn logout(State(state): State<ApiState>, headers: HeaderMap) -> ApiResult<Response> {
    if let Some(token) = session_token(&headers) {
        if state.sessions.accounts().is_some() {
            state.app.sign_out(&token).await?;
        } else {
            state.sessions.logout(&token);
        }
    }
    let mut response = StatusCode::NO_CONTENT.into_response();
    response
        .headers_mut()
        .insert(header::SET_COOKIE, state.sessions.clear_cookie());
    Ok(response)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetupRequest {
    /// The one-time token the server printed at its start.
    pub setup_token: String,
    pub username: String,
    pub display_name: String,
    pub password: String,
}

/// Creates the first administrator of a server without accounts and signs
/// them in. Works once, with the setup token the server printed.
#[utoipa::path(post, path = "/api/v1/setup", tag = "session",
    request_body = SetupRequest,
    responses(
        (status = 201, body = User, description = "The first administrator; the session cookie is set"),
        (status = 401, body = ErrorBody, description = "Wrong or used setup token"),
        (status = 409, body = ErrorBody, description = "The server is set up already"),
        (status = 429, body = ErrorBody, description = "Too many failed attempts"),
    ))]
pub async fn setup(
    State(state): State<ApiState>,
    addr: ClientAddr,
    headers: HeaderMap,
    ApiJson(body): ApiJson<SetupRequest>,
) -> ApiResult<Response> {
    let Some(policy) = state.sessions.accounts() else {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "conflict",
            "this host has no accounts",
        ));
    };
    let address = addr.key();
    if state.sessions.throttled(&address, None) {
        return Err(too_many());
    }
    if !state.app.accounts_need_setup().await? {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "conflict",
            "the server is set up already",
        ));
    }
    if !state.sessions.setup_token_matches(&body.setup_token) {
        state.sessions.record_failure(&address, None);
        tracing::warn!("setup with a wrong token");
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "unauthenticated",
            "the setup token is not valid",
        ));
    }
    let signed = state
        .app
        .set_up_first_admin(
            NewAccount {
                username: body.username,
                display_name: body.display_name,
                password: body.password,
                is_admin: true,
            },
            &client(&headers),
            policy,
        )
        .await?;
    state.sessions.consume_setup_token();
    Ok(signed_in(&state, StatusCode::CREATED, &signed.token, Some(signed.user)))
}

/// The signed-in account.
#[utoipa::path(get, path = "/api/v1/account", tag = "accounts",
    responses((status = 200, body = User), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)),
    security(("session" = [])))]
pub async fn get_account(State(state): State<ApiState>, Extension(me): Extension<Identity>) -> ApiResult<Json<User>> {
    Ok(Json(state.app.account(me.actor).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PasswordChange {
    pub current_password: String,
    pub new_password: String,
}

/// Changes the own password. Every other session of the account ends.
#[utoipa::path(put, path = "/api/v1/account/password", tag = "accounts",
    request_body = PasswordChange,
    responses(
        (status = 204, description = "Changed"),
        (status = 400, body = ErrorBody, description = "The new password is too short or too long"),
        (status = 403, body = ErrorBody, description = "The current password is not right"),
        (status = 429, body = ErrorBody, description = "Too many failed attempts"),
    ),
    security(("session" = [])))]
pub async fn change_password(
    State(state): State<ApiState>,
    Extension(me): Extension<Identity>,
    addr: ClientAddr,
    ApiJson(body): ApiJson<PasswordChange>,
) -> ApiResult<StatusCode> {
    let session = me
        .session
        .ok_or_else(|| ApiError::forbidden("accounts exist only on a server"))?;
    let account = me
        .user
        .as_ref()
        .map(|u| imgstow_application::accounts::username_key(&u.username));
    let address = addr.key();
    if state.sessions.throttled(&address, account.as_deref()) {
        return Err(too_many());
    }
    match state
        .app
        .change_password(me.actor, session, &body.current_password, &body.new_password)
        .await
    {
        Err(imgstow_application::AppError::Forbidden(message)) => {
            state.sessions.record_failure(&address, account.as_deref());
            Err(ApiError::forbidden(message))
        }
        other => other.map(|()| StatusCode::NO_CONTENT).map_err(ApiError::from),
    }
}

/// The own sessions, newest first.
#[utoipa::path(get, path = "/api/v1/account/sessions", tag = "accounts",
    responses((status = 200, body = [SessionInfo]), (status = 401, body = ErrorBody)),
    security(("session" = [])))]
pub async fn list_account_sessions(
    State(state): State<ApiState>,
    Extension(me): Extension<Identity>,
) -> ApiResult<Json<Vec<SessionInfo>>> {
    let policy = state.sessions.accounts().unwrap_or_default();
    Ok(Json(state.app.account_sessions(me.actor, me.session, policy).await?))
}

/// Ends one of the own sessions (for example on a lost device).
#[utoipa::path(delete, path = "/api/v1/account/sessions/{session_id}", tag = "accounts",
    params(("session_id" = String, Path)),
    responses((status = 204, description = "Ended"), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn revoke_account_session(
    State(state): State<ApiState>,
    Extension(me): Extension<Identity>,
    ApiPath(session_id): ApiPath<SessionId>,
) -> ApiResult<StatusCode> {
    state.app.revoke_session(me.actor, session_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Every account of the server (administrators).
#[utoipa::path(get, path = "/api/v1/users", tag = "accounts",
    responses((status = 200, body = [User]), (status = 403, body = ErrorBody)),
    security(("session" = [])))]
pub async fn list_users(
    State(state): State<ApiState>,
    Extension(me): Extension<Identity>,
) -> ApiResult<Json<Vec<User>>> {
    Ok(Json(state.app.list_users(me.actor).await?))
}

/// Creates an account (administrators).
#[utoipa::path(post, path = "/api/v1/users", tag = "accounts",
    request_body = NewAccount,
    responses(
        (status = 201, body = User),
        (status = 400, body = ErrorBody),
        (status = 403, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "The user name is taken"),
    ),
    security(("session" = [])))]
pub async fn create_user(
    State(state): State<ApiState>,
    Extension(me): Extension<Identity>,
    ApiJson(body): ApiJson<NewAccount>,
) -> ApiResult<(StatusCode, Json<User>)> {
    Ok((StatusCode::CREATED, Json(state.app.create_user(me.actor, body).await?)))
}

/// Changes an account: name, administrator, disabled (administrators). One
/// enabled administrator always remains.
#[utoipa::path(patch, path = "/api/v1/users/{user_id}", tag = "accounts",
    params(("user_id" = String, Path)),
    request_body = UserChanges,
    responses(
        (status = 200, body = User),
        (status = 403, body = ErrorBody),
        (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "Changed elsewhere, or no administrator would be left"),
    ),
    security(("session" = [])))]
pub async fn update_user(
    State(state): State<ApiState>,
    Extension(me): Extension<Identity>,
    ApiPath(user_id): ApiPath<UserId>,
    ApiJson(body): ApiJson<UserChanges>,
) -> ApiResult<Json<User>> {
    Ok(Json(state.app.update_user(me.actor, user_id, body).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PasswordReset {
    pub new_password: String,
}

/// Sets a new password for an account (administrators); its sessions end.
#[utoipa::path(put, path = "/api/v1/users/{user_id}/password", tag = "accounts",
    params(("user_id" = String, Path)),
    request_body = PasswordReset,
    responses((status = 204, description = "Set"), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn reset_user_password(
    State(state): State<ApiState>,
    Extension(me): Extension<Identity>,
    ApiPath(user_id): ApiPath<UserId>,
    ApiJson(body): ApiJson<PasswordReset>,
) -> ApiResult<StatusCode> {
    state.app.reset_password(me.actor, user_id, &body.new_password).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Ends every session of an account (administrators).
#[utoipa::path(delete, path = "/api/v1/users/{user_id}/sessions", tag = "accounts",
    params(("user_id" = String, Path)),
    responses((status = 204, description = "Ended"), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)),
    security(("session" = [])))]
pub async fn revoke_user_sessions(
    State(state): State<ApiState>,
    Extension(me): Extension<Identity>,
    ApiPath(user_id): ApiPath<UserId>,
) -> ApiResult<StatusCode> {
    state.app.revoke_user_sessions(me.actor, user_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::describe_agent;

    #[test]
    fn agents_are_described_shortly() {
        assert_eq!(
            describe_agent("Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0"),
            "Firefox on Linux"
        );
        assert_eq!(
            describe_agent(
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15"
            ),
            "Safari on macOS"
        );
        assert_eq!(describe_agent("curl/8"), "Other client");
    }
}

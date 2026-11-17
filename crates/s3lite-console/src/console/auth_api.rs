//! Auth endpoints: `GET/POST /login`, `POST /logout`, `GET /session`.
use super::backend::BackendError;
use super::http::{self, Resp};
use super::iam_port::{Identity, Permissions};
use super::login_limiter::source_ip;
use super::router::{Call, ConsoleApp};
use super::server_port::DEFAULT_MESSAGE;
use serde_json::json;
use std::time::Duration;

const LOGIN_BODY_LIMIT: usize = 64 * 1024;
const FAILED_LOGIN_DELAY: Duration = Duration::from_millis(300);

/// login_detail answers `GET /login`: the form strategy, no SSO redirect rules.
pub fn login_detail() -> Resp {
    http::json(
        200,
        &json!({ "loginStrategy": "form", "redirectRules": null }),
    )
}

async fn credentials(call: &mut Call) -> Result<(String, String), BackendError> {
    let raw = call.read_body(LOGIN_BODY_LIMIT).await?;
    let v: serde_json::Value =
        serde_json::from_slice(&raw).map_err(|_| BackendError::bad_request("invalid login request"))?;
    let field = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    Ok((field("accessKey"), field("secretKey")))
}

/// authenticate resolves login credentials: the root credentials first, then the built-in IAM users.
async fn authenticate(app: &ConsoleApp, access: &str, secret: &str) -> Result<Identity, BackendError> {
    if app.backend.authenticate(access, secret).is_ok() {
        return Ok(Identity {
            access_key: access.to_string(),
            owner: true,
            secret_key: secret.to_string(),
        });
    }
    let mut who = app.iam.login(access, secret).await?;
    who.secret_key = secret.to_string();
    Ok(who)
}

/// throttled answers a login attempt of a source that used up its attempts (429 with `Retry-After`).
fn throttled(retry_after_secs: u64) -> Resp {
    let err = BackendError::new(429, "too many login attempts, try again later");
    let mut resp = http::api_error(&err);
    http::set_header(&mut resp, "Retry-After", &retry_after_secs.to_string());
    resp
}

/// admit takes one login attempt of the request's source from the throttle (trusted-proxy aware).
fn admit(app: &ConsoleApp, call: &Call) -> Result<(), Resp> {
    let trusted = |ip: &str| app.env.is_trusted_proxy(ip);
    let source = source_ip(call.peer, &call.headers, &trusted);
    app.login_gate.admit(&source).map_err(throttled)
}

/// login answers `POST /login`: validates the credentials and sets the session cookie (204). Attempts are throttled per
/// source address before the credentials are looked at; a failed login also waits [`FAILED_LOGIN_DELAY`].
pub async fn login(app: &ConsoleApp, call: &mut Call) -> Resp {
    if let Err(resp) = admit(app, call) {
        return resp;
    }
    let (access, secret) = match credentials(call).await {
        Ok(c) => c,
        Err(e) => return http::api_error(&e),
    };
    let who = match authenticate(app, &access, &secret).await {
        Ok(who) => who,
        Err(e) => {
            tokio::time::sleep(FAILED_LOGIN_DELAY).await;
            return http::api_error(&e);
        }
    };
    let token = app.sessions.create(&who);
    http::with_cookie(http::empty(204), &token, app.sessions.ttl().as_secs())
}

/// oauth2_auth answers `POST /login/oauth2/auth`: the console has no OpenID provider flow, so like the Go console
/// without a matching provider the exchange fails with the generic error.
pub fn oauth2_auth() -> Resp {
    http::api_error(&BackendError { status: 500, message: DEFAULT_MESSAGE.into(), detail: DEFAULT_MESSAGE.into() })
}

/// logout answers `POST /logout`: drops the session and clears the cookie.
pub fn logout(app: &ConsoleApp, call: &Call) -> Resp {
    if let Some(token) = http::session_token(&call.headers) {
        app.sessions.remove(&token);
    }
    http::with_cookie(http::empty(200), "", 0)
}

/// session answers `GET /session`: the permissions come from the policies of the logged-in identity.
pub async fn session(app: &ConsoleApp, who: &Identity) -> Resp {
    let permissions: Permissions = match app.iam.permissions(who).await {
        Ok(p) => p,
        Err(e) => return http::api_error(&e),
    };
    http::json(
        200,
        &json!({
            "status": "ok",
            "features": [],
            "distributedMode": true,
            "serverEndPoint": app.backend.endpoint(),
            "permissions": permissions,
            "accountAccessKey": who.access_key,
            "allowResources": null,
            "envConstants": { "maxConcurrentDownloads": 20, "maxConcurrentUploads": 10 },
        }),
    )
}

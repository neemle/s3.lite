use crate::cmd::*;
use crate::prelude::*;
use s3lite_urlkit as url;
use crate::internal::config::identity::ldap as idldap;
use crate::domain::kernel::net as gonet;
use crate::pkg::ldap as xldap;
use crate::internal::config::identity::plugin as idplugin;
use s3lite_time::Timestamp;
use crate::pkg::{policy, wildcard};
use http::Method;
use crate::cmd::rest_kit;
use crate::cmd::rest_kit::routes::{RouteReq, RouteTable};
use s3lite_types::reloc::iam::{EXP_CLAIM, LDAP_ACTUAL_USER, LDAP_ATTRIB_PREFIX, LDAP_USER, LDAP_USER_N};
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult, RestReq};
use crate::internal::{arn, auth, logger};
use crate::internal::config::identity::openid;
use crate::admin_types;
use s3lite_ctx::Ctx;
use sha2::{Digest, Sha256};
use crate::cmd::sts_handlers::constants::{CLIENT_CERTIFICATE, CLIENT_GRANTS, CUSTOM_TOKEN_IDENTITY, LDAP_IDENTITY, STS_ACTION, STS_API_VERSION, STS_LDAP_PASSWORD, STS_LDAP_USERNAME, STS_TOKEN, STS_VERSION, STS_WEB_IDENTITY_TOKEN, WEB_IDENTITY};
use crate::cmd::sts_handlers::sts_claims::StsClaims;
use crate::cmd::sts_handlers::sts_api_handlers::StsAPIHandlers;
use crate::cmd::sts_handlers::sts_ldap_login_rate_limiter::StsLDAPLoginRateLimiter;
use crate::cmd::sts_handlers::sts_ldap_login_reservation::StsLDAPLoginReservation;
use crate::cmd::sts_handlers::sts_ldap_login_key_limiter_set_inner::StsLDAPLoginKeyLimiterSetInner;
use crate::cmd::sts_handlers::sts_ldap_login_key_limiter_set::StsLDAPLoginKeyLimiterSet;
use crate::cmd::sts_handlers::sts_ldap_error::StsLdapError;

/// A form post without query parameters (the AssumeRole family that reads its parameters from the body).
fn form_post_without_query(request: &RouteReq) -> bool {
    let header = |name: ::http::header::HeaderName| request.headers.get(name).and_then(|value| value.to_str().ok()).unwrap_or_default().to_string();
    wildcard::match_simple("application/x-www-form-urlencoded*", &header(::http::header::CONTENT_TYPE)) && request.uri.query().is_none_or(str::is_empty)
}

/// A request signed with SigV4.
fn signed_v4(request: &RouteReq) -> bool {
    let auth = request.headers.get(::http::header::AUTHORIZATION).and_then(|value| value.to_str().ok()).unwrap_or_default();
    wildcard::match_simple(&format!("{}*", SIGN_V4_ALGORITHM), auth)
}

/// The STS routes (AWS STS compatible APIs, `POST /`) and the claim that tells the server which requests are theirs: the
/// path space is shared with S3, so the surface claims by the same rules the routes match by.
pub fn sts_routes(app: &'static AppState) -> (axum::Router, rest_kit::routes::Claim) {
    // Initialize STS.
    let sts = StsAPIHandlers::new(app);
    let mut sts_router = RouteTable::new("");
    let post = [Method::POST];

    // Assume roles with no JWT, handles AssumeRole.
    sts_router.route(&post, "/").matcher(|request| form_post_without_query(request) && signed_v4(request)).native(sn!(app, sts, assume_role, "AssumeRole", "AssumeRole", &[]));
    // Assume roles with JWT handler, handles both ClientGrants and WebIdentity (and LDAP, which is a form post too).
    sts_router.route(&post, "/").matcher(form_post_without_query).native(sn!(app, sts, assume_role_with_sso, "AssumeRoleWithSSO", "AssumeRoleSSOCommon", &[STS_LDAP_PASSWORD]));
    sts_router.route(&post, "/").native(sn!(app, sts, assume_role_with_client_grants, "AssumeRoleWithClientGrants", "AssumeRoleSSOCommon", &[STS_LDAP_PASSWORD]))
        .queries(&[STS_ACTION, CLIENT_GRANTS, STS_VERSION, STS_API_VERSION, STS_TOKEN, "{Token:.*}"]);
    sts_router.route(&post, "/").native(sn!(app, sts, assume_role_with_web_identity, "AssumeRoleWithWebIdentity", "AssumeRoleSSOCommon", &[STS_LDAP_PASSWORD]))
        .queries(&[STS_ACTION, WEB_IDENTITY, STS_VERSION, STS_API_VERSION, STS_WEB_IDENTITY_TOKEN, "{Token:.*}"]);
    sts_router.route(&post, "/").native(sn!(app, sts, assume_role_with_ldap_identity, "AssumeRoleWithLDAPIdentity", "AssumeRoleWithLDAPIdentity", &[STS_LDAP_PASSWORD]))
        .queries(&[STS_ACTION, LDAP_IDENTITY, STS_VERSION, STS_API_VERSION, STS_LDAP_USERNAME, "{LDAPUsername:.*}", STS_LDAP_PASSWORD, "{LDAPPassword:.*}"]);
    sts_router.route(&post, "/").native(sn!(app, sts, assume_role_with_certificate, "AssumeRoleWithCertificate", "AssumeRoleWithCertificate", &[]))
        .queries(&[STS_ACTION, CLIENT_CERTIFICATE, STS_VERSION, STS_API_VERSION]);
    sts_router.route(&post, "/").native(sn!(app, sts, assume_role_with_custom_token, "AssumeRoleWithCustomToken", "AssumeRoleWithCustomToken", &[STS_TOKEN]))
        .queries(&[STS_ACTION, CUSTOM_TOKEN_IDENTITY, STS_VERSION, STS_API_VERSION]);

    sts_router.traced(rest_kit::TraceCfg { app, internode: false });
    let claim = sts_router.claim();
    (sts_router.into_router(), claim)
}

pub fn api_to_sts_error(auth_err: APIErrorCode) -> STSErrorCode {
    if auth_err == ERR_SIGNATURE_DOES_NOT_MATCH || auth_err == ERR_INVALID_ACCESS_KEY_ID || auth_err == ERR_ACCESS_KEY_DISABLED {
        return ERR_STS_ACCESS_DENIED;
    } else if auth_err == ERR_SERVER_NOT_INITIALIZED {
        return ERR_STS_NOT_INITIALIZED;
    } else if auth_err == ERR_INTERNAL_ERROR {
        return ERR_STS_INTERNAL_ERROR;
    }
    ERR_STS_ACCESS_DENIED
}

pub fn new_stsldap_login_rate_limiter(refill_every: Duration, burst: i32, ttl: Duration) -> StsLDAPLoginRateLimiter {
    StsLDAPLoginRateLimiter {
        source: Arc::new(new_stsldap_login_key_limiter_set(refill_every, burst, ttl)),
    }
}

pub(crate) fn new_stsldap_login_key_limiter_set(refill_every: Duration, burst: i32, ttl: Duration) -> StsLDAPLoginKeyLimiterSet {
    StsLDAPLoginKeyLimiterSet {
        refill_every,
        burst,
        ttl,
        mu: parking_lot::Mutex::new(StsLDAPLoginKeyLimiterSetInner {
            last_cleanup: Timestamp::zero(),
            entries: HashMap::new(),
        }),
    }
}

/// ldapOffRuntime runs a blocking LDAP exchange (bind, user and group lookup: network round trips that wait for the
/// directory) on the blocking pool with the LDAP configuration read-locked, so a slow directory parks a pool thread and
/// never an async worker of the runtime that serves every other request.
pub async fn ldap_off_runtime<T, F>(cfg: &'static parking_lot::RwLock<idldap::Config>, f: F) -> anyhow::Result<T>
where
    T: Send + 'static,
    F: FnOnce(&idldap::Config) -> anyhow::Result<T> + Send + 'static,
{
    tokio::task::spawn_blocking(move || f(&cfg.read())).await.map_err(ldap_task_failure).and_then(std::convert::identity)
}

/// The failure of the blocking task of an LDAP exchange (it panicked or was cancelled).
fn ldap_task_failure(join: tokio::task::JoinError) -> anyhow::Error {
    anyhow::anyhow!("LDAP task failed: {}", join)
}

pub fn get_stsldap_login_source_ip(iam: &IamState, rest_request: &RestReq) -> String {
    let peer_ip = get_stsldap_login_canonical_ip(&rest_request.remote);
    let mut source_ip = peer_ip.clone();
    if source_ip == "" {
        source_ip = get_stsldap_login_peer_addr(&rest_request.remote);
    }
    // globalIAMSys != nil -- always set once handlers are serving
    if peer_ip != "" && iam.iam_sys.ldap_config().read().is_sts_trusted_proxy(&peer_ip) {
        let forwarded_ip = get_stsldap_trusted_proxy_source_ip(iam, rest_request);
        if forwarded_ip != "" {
            return forwarded_ip;
        }
    }
    source_ip
}

// getSTSLDAPTrustedProxySourceIP resolves the client IP for a request whose peer
// is an allow-listed trusted proxy. A single clean X-Real-IP is preferred; for
// X-Forwarded-For we walk the chain right-to-left and skip trusted-proxy hops,
// returning the first untrusted address. The XFF result ignores any client-
// supplied (left-most) value unless the entire chain to its right is trusted,
// which an external client cannot forge.
//
// X-Real-IP, unlike XFF, is a single value with no chain, so it cannot be
// validated against the allowlist: it is trusted verbatim. The deployment
// contract is therefore that the trusted proxy MUST overwrite (not pass through)
// any client-supplied X-Real-IP; otherwise an attacker can vary it per request
// to evade per-source throttling. This is the standard reverse-proxy real-IP
// contract; reordering to prefer XFF would not remove the dependency, only move
// it (an X-Real-IP-only proxy would then be evaded via an injected XFF header).
//
// The RFC 7239 Forwarded header is intentionally not honored here; such
// deployments fall back to the safe peer-address bucket.
pub fn get_stsldap_trusted_proxy_source_ip(iam: &IamState, rest_request: &RestReq) -> String {
    let real_ip = get_stsldap_login_canonical_ip(rest_request.header("x-real-ip"));
    if real_ip != "" {
        return real_ip;
    }

    let forwarded: Vec<String> = rest_request.header("x-forwarded-for").split(",").map(std::string::ToString::to_string).collect();
    for i in (0..forwarded.len()).rev() {
        let ip = get_stsldap_login_canonical_ip(&forwarded[i]);
        if ip == "" || iam.iam_sys.ldap_config().read().is_sts_trusted_proxy(&ip) {
            continue;
        }
        return ip;
    }
    String::new()
}

pub fn get_stsldap_login_peer_addr(remote_addr: &str) -> String {
    match gonet::split_host_port(remote_addr) {
        Ok((source_ip, _)) => source_ip.to_string(),
        Err(_) => remote_addr.to_string(),
    }
}

pub fn get_stsldap_login_canonical_ip(address: &str) -> String {
    let address = get_stsldap_login_peer_addr(address);
    let address = address.trim();
    let address = address.strip_prefix("[").unwrap_or(address);
    let address = address.strip_suffix("]").unwrap_or(address);
    if let Ok(ip) = address.parse::<std::net::IpAddr>() {
        return ip.to_canonical().to_string();
    }
    String::new()
}

// reserveSTSLDAPLogin acquires an immediate token from the per-source limiter
// before contacting LDAP. Call Commit on auth failures and Cancel when the
// attempt should not count as an authentication failure.
pub(crate) fn reserve_stsldap_login(limiter: &StsLDAPLoginRateLimiter, iam: &IamState, rest_request: &RestReq) -> Option<StsLDAPLoginReservation> {
    limiter.reserve(&get_stsldap_login_source_ip(iam, rest_request))
}

pub(crate) fn ldap_bind_error_to_sts(err: &Error) -> (STSErrorCode, Option<Error>) {
    if idldap::is_auth_error(err) {
        return (ERR_STS_INVALID_PARAMETER_VALUE, Some(anyhow::Error::new(StsLdapError::AuthenticationFailed)));
    }
    (ERR_STS_UPSTREAM_ERROR, None)
}

// The handlers answer in the STS formats: `c.sts_fail*` is the XML error reply, `c.ok_xml` the XML success reply. The
// `claims` a handler fills go to its audit entry (the kit writes it when the reply is built).

/// The error reply of a request that is not of the API version of STS.
pub(super) fn check_sts_version(call: &AdminCall, form: &url::Values) -> std::result::Result<(), AdminErr> {
    let version = form.get_value(STS_VERSION);
    if version != STS_API_VERSION {
        return Err(call.sts_fail_msg(ERR_STS_MISSING_PARAMETER, format!("Invalid STS API version {version}, expecting {STS_API_VERSION}")));
    }
    Ok(())
}

/// The error reply of a request for an action that the handler does not serve.
pub(super) fn check_sts_action(call: &AdminCall, action: &str, served: &[&str]) -> std::result::Result<(), AdminErr> {
    if served.contains(&action) {
        return Ok(());
    }
    Err(call.sts_fail_msg(ERR_STS_INVALID_PARAMETER_VALUE, format!("Unsupported action {action}")))
}

/// The parent user of the credentials of an OpenID login: the hash of the subject and the issuer. The issuer is typically
/// the provider URL, with `/` characters, so it is hashed and encoded here: there is a policy mapping stored on drives whose
/// file name is this parent user, so it needs to have only valid file name characters and a bounded length.
pub fn openid_parent_user(subject: &str, issuer: &str) -> String {
    use base64::Engine;
    let digest = Sha256::digest(format!("openid:{subject}:{issuer}").as_bytes());
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest)
}

/// The error code of a token that did not validate: an expired token has the code of the API it was sent to.
pub fn sso_token_err_code(err: &Error, action: &str) -> STSErrorCode {
    if s3lite_errkit::find::<_, openid::ErrTokenExpiredT>(err).is_none() {
        return ERR_STS_INVALID_PARAMETER_VALUE;
    }
    if action == CLIENT_GRANTS { ERR_STS_CLIENT_GRANTS_EXPIRED_TOKEN } else { ERR_STS_WEB_IDENTITY_EXPIRED_TOKEN }
}

/// A string claim, "" when it is missing or not a string.
pub(super) fn string_claim(claims: &StsClaims, name: &str) -> String {
    claims.get(name).and_then(serde_json::Value::as_str).unwrap_or_default().to_string()
}

/// The response of the SSO login: its shape is the one of the action.
pub(super) fn sso_response(action: &str, cred: auth::Credentials, subject: String, request_id: String) -> Vec<u8> {
    if action == CLIENT_GRANTS {
        let mut response = AssumeRoleWithClientGrantsResponse { result: ClientGrantsResult { credentials: cred, subject_from_token: subject, ..Default::default() }, ..Default::default() };
        response.response_metadata.request_id = request_id;
        return encode_response(&response);
    }
    let mut response = AssumeRoleWithWebIdentityResponse { result: WebIdentityResult { credentials: cred, subject_from_web_identity_token: subject, ..Default::default() }, ..Default::default() };
    response.response_metadata.request_id = request_id;
    encode_response(&response)
}

/// The claims of the credentials of an LDAP login: the expiry, the user (normalized DN, actual DN and login name) and the
/// attributes the lookup found (as `ldap:<attribute>`).
pub(super) fn ldap_claims(claims: &mut StsClaims, lookup: &xldap::DNSearchResult, username: &str, expiry: std::time::Duration) {
    claims.insert(EXP_CLAIM.to_string(), serde_json::json!((utc_now() + chrono::Duration::from_std(expiry).unwrap_or_default()).timestamp()));
    claims.insert(LDAP_USER.to_string(), serde_json::json!(lookup.norm_dn));
    claims.insert(LDAP_ACTUAL_USER.to_string(), serde_json::json!(lookup.actual_dn));
    claims.insert(LDAP_USER_N.to_string(), serde_json::json!(username));
    // Add lookup up LDAP attributes as claims.
    for (attrib, value) in &lookup.attributes {
        claims.insert(LDAP_ATTRIB_PREFIX.to_string() + attrib, serde_json::json!(value));
    }
}

//! The STS API (`POST /` on the S3 endpoint) as native handlers: the surface claims the requests of its six flavours (and no
//! others), every flavour answers in the AWS XML error format (missing parameters, bad actions, a server whose IAM is not
//! ready), the form of a request is read once from the query and the body, and the pure parts behind the handlers (error
//! codes, the parent user of an OpenID login, expiries, the source of an LDAP login) are right.
use axum::body::Body;
use s3lite_api::cmd::rest_kit::routes::RouteReq;
use s3lite_api::cmd::rest_kit::{AdminCall, AdminErr, RestReq, is_form_content_type, sts_form_values};
use anyhow::anyhow;
use axum::http::header;
use s3lite_api::cmd::{
    ERR_STSIAM_NOT_INITIALIZED, ERR_STS_ACCESS_DENIED, ERR_STS_CLIENT_GRANTS_EXPIRED_TOKEN,
    ERR_STS_INSECURE_CONNECTION, ERR_STS_INTERNAL_ERROR, ERR_STS_INVALID_CLIENT_CERTIFICATE,
    ERR_STS_INVALID_CLIENT_GRANTS_TOKEN, ERR_STS_INVALID_PARAMETER_VALUE,
    ERR_STS_MALFORMED_POLICY_DOCUMENT, ERR_STS_MISSING_PARAMETER, ERR_STS_NOT_INITIALIZED,
    ERR_STS_TOO_MANY_INTERMEDIATE_C_AS, ERR_STS_UPSTREAM_ERROR, ERR_STS_WEB_IDENTITY_EXPIRED_TOKEN,
    StsAPIHandlers, StsClaims, api_to_sts_error, cert_expiry, custom_token_expiry,
    get_stsldap_login_canonical_ip, get_stsldap_login_peer_addr, get_stsldap_login_source_ip,
    get_stsldap_trusted_proxy_source_ip, new_stsldap_login_rate_limiter, openid_parent_user, reply,
    sso_token_err_code, sts_error_body, sts_routes, sts_throttled_body,
};
use s3lite_auth::auth;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_services::cmd::{
    AppState, AuthCtx, AuthPorts, BucketEncryptionQueries, BucketMetadataStore,
    BucketObjectLockQueries, BucketPolicyQueries, BucketQuotaQueries, BucketVersioningQueries,
    LifecycleSysHandle, PoolDecommissionControl, ReplicationStatsReports, SrDepsPorts, TierLookup,
    handlers, new_iam_handle,
};
use s3lite_types::reloc::api_errors::{
    ERR_ACCESS_DENIED, ERR_ACCESS_KEY_DISABLED, ERR_INTERNAL_ERROR, ERR_INVALID_ACCESS_KEY_ID,
    ERR_INVALID_DIGEST, ERR_SERVER_NOT_INITIALIZED, ERR_SIGNATURE_DOES_NOT_MATCH,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_time::Timestamp;
use std::time::Duration;
use tower::ServiceExt;

const FORM: &str = "application/x-www-form-urlencoded";
const SIGNED: &str = "AWS4-HMAC-SHA256 Credential=minioadmin/20260101/us-east-1/sts/aws4_request, SignedHeaders=host;x-amz-date, Signature=00";

fn fresh() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

/// A state with an IAM system that has not loaded yet (the state of a server that has just started).
fn fresh_iam() -> &'static AppState {
    let state = fresh();
    *state.iam.iam_sys.write() = Some(new_iam_handle(AuthCtx::of(state)));
    state
}

/// What a request got: status, headers and body text.
struct Reply {
    status: u16,
    headers: http::HeaderMap,
    body: String,
}

impl Reply {
    fn header(&self, name: &str) -> &str {
        self.headers.get(name).and_then(|headers| headers.to_str().ok()).unwrap_or_default()
    }

    /// The reply is an STS error in the AWS XML format with the status, the code and (a part of) the message.
    fn assert_sts_error(&self, status: u16, code: &str, message: &str) {
        assert_eq!(self.status, status, "{}", self.body);
        assert_eq!(self.header("content-type"), "application/xml", "{}", self.body);
        assert!(self.body.starts_with("<?xml"), "{}", self.body);
        assert!(self.body.contains("<ErrorResponse"), "{}", self.body);
        assert!(self.body.contains(&format!("<Code>{code}</Code>")), "{}", self.body);
        assert!(self.body.contains("<Message>") && self.body.contains(message), "{}", self.body);
        assert!(self.body.contains("<RequestId>"), "{}", self.body);
        assert!(!self.header("x-amz-request-id").is_empty(), "the standard headers are on the reply");
    }
}

fn head(method: &str, uri: &str, ctype: Option<&str>, auth: Option<&str>) -> http::request::Builder {
    let mut test_uri = http::Request::builder().method(method).uri(uri);
    if let Some(ctype) = ctype {
        test_uri = test_uri.header("content-type", ctype);
    }
    if let Some(auth) = auth {
        test_uri = test_uri.header("authorization", auth);
    }
    test_uri
}

async fn send(state: &'static AppState, request: http::request::Builder, body: impl Into<Body>) -> Reply {
    let (router, _) = sts_routes(state);
    let response = router.oneshot(request.body(body.into()).unwrap()).await.unwrap();
    let (parts, body) = response.into_parts();
    let body = axum::body::to_bytes(body, 1 << 20).await.unwrap();
    Reply { status: parts.status.as_u16(), headers: parts.headers, body: String::from_utf8_lossy(&body).into_owned() }
}

/// A form post without query.
async fn form(state: &'static AppState, body: &str) -> Reply {
    send(state, head("POST", "/", Some(FORM), None), body.to_string()).await
}

/// A post with a query only.
async fn query(state: &'static AppState, uri: &str) -> Reply {
    send(state, head("POST", uri, None, None), Body::empty()).await
}

fn claims(method: &str, uri: &str, ctype: Option<&str>, auth: Option<&str>) -> bool {
    let (_router, claim) = sts_routes(fresh());
    let (parts, _) = head(method, uri, ctype, auth).body(()).unwrap().into_parts();
    claim.matches(&RouteReq { method: &parts.method, uri: &parts.uri, headers: &parts.headers })
}

// ---------------------------------------------------------------------------------------------------------------------
// The claim of the surface and the routes
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn every_flavour_is_claimed_by_its_own_rules() {
    // AssumeRole: a signed form post; the same post without signature is the SSO route's, and both are the surface's.
    assert!(claims("POST", "/", Some(FORM), Some(SIGNED)), "AssumeRole");
    assert!(claims("POST", "/", Some("application/x-www-form-urlencoded; charset=utf-8"), None), "AssumeRoleWithSSO, with a charset");
    for uri in [
        "/?Action=AssumeRoleWithClientGrants&Version=2011-06-15&Token=jwt",
        "/?Action=AssumeRoleWithWebIdentity&Version=2011-06-15&WebIdentityToken=jwt",
        "/?Action=AssumeRoleWithLDAPIdentity&Version=2011-06-15&LDAPUsername=u&LDAPPassword=p",
        "/?Action=AssumeRoleWithCertificate&Version=2011-06-15",
        "/?Action=AssumeRoleWithCustomToken&Version=2011-06-15&Token=t&RoleArn=arn:x",
    ] {
        assert!(claims("POST", uri, None, None), "{uri}");
    }
}

#[test]
fn what_is_not_sts_is_not_claimed() {
    assert!(!claims("GET", "/", Some(FORM), None), "ListBuckets");
    assert!(!claims("PUT", "/", Some(FORM), None), "a PUT");
    assert!(!claims("POST", "/bucket?Action=AssumeRoleWithCertificate&Version=2011-06-15", None, None), "a bucket path");
    assert!(!claims("POST", "/", None, None), "no form and no query");
    assert!(!claims("POST", "/?delete", Some(FORM), None), "a form post with a query is S3 (multi object delete) unless it names the action");
    for uri in [
        "/?Action=AssumeRoleWithClientGrants&Version=2011-06-15",
        "/?Action=AssumeRoleWithWebIdentity&Version=2011-06-15",
        "/?Action=AssumeRoleWithLDAPIdentity&Version=2011-06-15&LDAPUsername=u",
        "/?Action=AssumeRoleWithCertificate&Version=2012-01-01",
        "/?Action=AssumeRoleWithCustomToken",
        "/?Action=Other&Version=2011-06-15",
    ] {
        assert!(!claims("POST", uri, None, None), "{uri}: a required query value is missing");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_path_the_routes_serve_for_other_methods_is_405_and_the_rest_404_in_json() {
    let state = fresh();
    let reply = send(state, head("GET", "/", Some(FORM), None), Body::empty()).await;
    assert_eq!((reply.status, reply.header("content-type")), (405, "application/json"), "{}", reply.body);
    let reply = query(state, "/?Action=AssumeRoleWithClientGrants&Version=2011-06-15").await;
    assert_eq!((reply.status, reply.header("content-type")), (404, "application/json"), "no token: no route");
    let reply = send(state, head("POST", "/other", Some(FORM), None), Body::empty()).await;
    assert_eq!(reply.status, 404, "{}", reply.body);
}

// ---------------------------------------------------------------------------------------------------------------------
// The errors of every flavour, in the STS XML format
// ---------------------------------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn sso_form_without_version_or_with_another_action_is_refused() {
    let state = fresh();
    form(state, "Action=AssumeRoleWithWebIdentity&WebIdentityToken=t").await.assert_sts_error(400, "MissingParameter", "Invalid STS API version , expecting 2011-06-15");
    form(state, "Action=AssumeRoleWithWebIdentity&Version=2012-01-01").await.assert_sts_error(400, "MissingParameter", "Invalid STS API version 2012-01-01");
    form(state, "Action=Nope&Version=2011-06-15").await.assert_sts_error(400, "InvalidParameterValue", "Unsupported action Nope");
    form(state, "Version=2011-06-15").await.assert_sts_error(400, "InvalidParameterValue", "Unsupported action ");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_whose_iam_is_not_ready_answers_503_for_every_login() {
    let state = fresh_iam();
    let logins = [
        "Action=AssumeRoleWithWebIdentity&Version=2011-06-15&WebIdentityToken=t",
        "Action=AssumeRoleWithClientGrants&Version=2011-06-15&Token=t",
        "Action=AssumeRoleWithLDAPIdentity&Version=2011-06-15&LDAPUsername=u&LDAPPassword=p",
    ];
    for body in logins {
        form(state, body).await.assert_sts_error(503, "STSIAMNotInitialized", "IAM sub-system is being initialized");
        query(state, &format!("/?{body}")).await.assert_sts_error(503, "STSIAMNotInitialized", "IAM sub-system is being initialized");
    }
    for uri in ["/?Action=AssumeRoleWithCertificate&Version=2011-06-15", "/?Action=AssumeRoleWithCustomToken&Version=2011-06-15"] {
        query(state, uri).await.assert_sts_error(503, "STSIAMNotInitialized", "IAM sub-system is being initialized");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn ldap_login_needs_a_user_and_a_password() {
    let state = fresh_iam();
    let base = "Action=AssumeRoleWithLDAPIdentity&Version=2011-06-15";
    for extra in ["", "&LDAPUsername=u", "&LDAPPassword=p", "&LDAPUsername=&LDAPPassword=p", "&LDAPUsername=u&LDAPPassword="] {
        form(state, &format!("{base}{extra}")).await.assert_sts_error(400, "MissingParameter", "LDAPUsername and LDAPPassword cannot be empty");
    }
    // a query that has both keys (with an empty password) reaches the handler as well
    query(state, &format!("/?{base}&LDAPUsername=u&LDAPPassword=")).await.assert_sts_error(400, "MissingParameter", "LDAPUsername and LDAPPassword cannot be empty");
}

#[tokio::test(flavor = "multi_thread")]
async fn assume_role_checks_the_version_and_the_action_before_it_reports_the_signature() {
    let state = fresh();
    let signed = |body: &'static str| send(state, head("POST", "/", Some(FORM), Some(SIGNED)), body);
    signed("Action=AssumeRole").await.assert_sts_error(400, "MissingParameter", "Invalid STS API version , expecting 2011-06-15");
    signed("Action=AssumeRoleWithWebIdentity&Version=2011-06-15").await.assert_sts_error(400, "InvalidParameterValue", "Unsupported action AssumeRoleWithWebIdentity");
    // a valid STS request with a signature that does not verify
    let request = signed("Action=AssumeRole&Version=2011-06-15").await;
    assert_eq!(request.status, 403, "{}", request.body);
    assert!(request.body.contains("<Code>AccessDenied</Code>") || request.body.contains("<Code>STSNotInitialized</Code>"), "{}", request.body);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_form_that_cannot_be_read_is_an_invalid_parameter() {
    let state = fresh();
    form(state, "Action=%zz&Version=2011-06-15").await.assert_sts_error(400, "InvalidParameterValue", "invalid URL escape");
    let huge = format!("Action=AssumeRoleWithWebIdentity&Version=2011-06-15&WebIdentityToken={}", "a".repeat(10 * 1024 * 1024 + 1));
    let reply = send(state, head("POST", "/", Some(FORM), None), huge).await;
    reply.assert_sts_error(400, "InvalidParameterValue", "http: POST too large");
}

// ---------------------------------------------------------------------------------------------------------------------
// The kit calls and the handlers called directly
// ---------------------------------------------------------------------------------------------------------------------

/// A call as the route table would hand it to a handler.
fn call(state: &'static AppState, method: &str, uri: &str, ctype: Option<&str>, body: &str) -> AdminCall {
    let request = head(method, uri, ctype, None).body(Body::from(body.to_string())).unwrap();
    AdminCall::new(state, "Test", RestReq::new(request), (s3lite_ctx::Ctx::background(), Default::default()))
}

async fn text(AdminErr(response): AdminErr) -> (u16, String, String) {
    let retry = response.headers().get("retry-after").and_then(|headers| headers.to_str().ok()).unwrap_or_default().to_string();
    let status = response.status().as_u16();
    let body = axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (status, String::from_utf8_lossy(&body).into_owned(), retry)
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_body_of_a_form_post_is_read() {
    let mut admin_call = call(fresh(), "POST", "/?Action=A", Some(FORM), "Version=2011-06-15");
    assert_eq!(admin_call.sts_body().await.unwrap(), "Version=2011-06-15");
    let mut admin_call = call(fresh(), "POST", "/?Action=A", Some("application/json"), "{\"Version\":1}");
    assert!(admin_call.sts_body().await.unwrap().is_empty(), "another content type is not a form");
    let mut admin_call = call(fresh(), "POST", "/?Action=A&Version=x", Some(FORM), "Version=2011-06-15&Extra=1");
    let form = admin_call.sts_read_form().await.ok().expect("a form");
    assert_eq!((form.get_value("Action"), form.get_value("Version"), form.get_value("Extra")), ("A".into(), "2011-06-15".into(), "1".into()), "the body wins, the query adds");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_ldap_handler_refuses_an_empty_password_without_the_iam() {
    let state = fresh_iam();
    let handlers = StsAPIHandlers::new(state);
    let mut claims = StsClaims::default();
    let admin_call = call(state, "POST", "/", Some(FORM), "Action=AssumeRoleWithLDAPIdentity&Version=2011-06-15&LDAPUsername=u");
    let (status, body, _) = text(handlers.assume_role_with_ldap_identity(admin_call, &mut claims).await.err().expect("an error reply")).await;
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("<Code>MissingParameter</Code>"), "{body}");
    assert!(claims.is_empty(), "nothing was granted");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_custom_token_handler_needs_a_ready_iam_first() {
    let state = fresh_iam();
    let mut claims = StsClaims::default();
    let admin_call = call(state, "POST", "/?Action=AssumeRoleWithCustomToken&Version=2011-06-15&Token=t", None, "");
    let (status, body, _) = text(StsAPIHandlers::new(state).assume_role_with_custom_token(admin_call, &mut claims).await.err().expect("an error reply")).await;
    assert_eq!(status, 503, "{body}");
    assert!(body.contains("<Code>STSIAMNotInitialized</Code>"), "{body}");
}

// ---------------------------------------------------------------------------------------------------------------------
// The pure parts
// ---------------------------------------------------------------------------------------------------------------------

fn assert_form_content_types() {
    assert!(is_form_content_type("application/x-www-form-urlencoded"));
    assert!(is_form_content_type(" Application/X-WWW-Form-Urlencoded ; charset=utf-8"));
    assert!(!is_form_content_type("application/json") && !is_form_content_type("multipart/form-data; boundary=x") && !is_form_content_type(""));
}

fn assert_form_body_and_query_merge() {
    let form = sts_form_values("Action=Q&Q=1&Q=2", FORM, b"Action=B&Version=2011-06-15").unwrap();
    assert_eq!(form.get_value("Action"), "B", "the body is first");
    assert_eq!(form.get_value("Version"), "2011-06-15");
    assert_eq!(form["Q"], ["1", "2"], "the values of a key keep their order");
    assert_eq!(form["Action"], ["B", "Q"], "the query adds its values after those of the body");
}

fn assert_form_edge_cases() {
    let query_only = sts_form_values("Action=Q", "application/json", b"Action=B").unwrap();
    assert_eq!(query_only.get_value("Action"), "Q", "a body that is not a form is not read");
    assert!(sts_form_values("", FORM, b"").unwrap().is_empty());
    assert_eq!(sts_form_values("", FORM, b"a=%41+b&c").unwrap().get_value("a"), "A b");
    assert!(sts_form_values("", FORM, b"a=%zz").is_err(), "a malformed escape is an error");
    assert!(sts_form_values("a=%zz", "", b"").is_err(), "in the query as well");
}

#[test]
fn a_form_is_the_body_of_a_form_post_and_the_query() {
    assert_form_content_types();

    assert_form_body_and_query_merge();

    assert_form_edge_cases();
}

#[test]
fn every_sts_error_code_has_its_status_and_wire_code() {
    for (code, status, wire) in [
        (ERR_STS_ACCESS_DENIED, 403, "AccessDenied"),
        (ERR_STS_MISSING_PARAMETER, 400, "MissingParameter"),
        (ERR_STS_INVALID_PARAMETER_VALUE, 400, "InvalidParameterValue"),
        (ERR_STS_WEB_IDENTITY_EXPIRED_TOKEN, 400, "ExpiredToken"),
        (ERR_STS_CLIENT_GRANTS_EXPIRED_TOKEN, 400, "ExpiredToken"),
        (ERR_STS_INVALID_CLIENT_GRANTS_TOKEN, 400, "InvalidClientGrantsToken"),
        (ERR_STS_MALFORMED_POLICY_DOCUMENT, 400, "MalformedPolicyDocument"),
        (ERR_STS_INSECURE_CONNECTION, 400, "InsecureConnection"),
        (ERR_STS_INVALID_CLIENT_CERTIFICATE, 400, "InvalidClientCertificate"),
        (ERR_STS_TOO_MANY_INTERMEDIATE_C_AS, 400, "TooManyIntermediateCAs"),
        (ERR_STS_NOT_INITIALIZED, 503, "STSNotInitialized"),
        (ERR_STSIAM_NOT_INITIALIZED, 503, "STSIAMNotInitialized"),
        (ERR_STS_UPSTREAM_ERROR, 500, "InternalError"),
        (ERR_STS_INTERNAL_ERROR, 500, "InternalError"),
    ] {
        let (got, body) = sts_error_body("REQ1", code, None);
        let body = String::from_utf8(body).unwrap();
        assert_eq!(got, status, "{wire}");
        assert!(body.contains(&format!("<Code>{wire}</Code>")) && body.contains("<RequestId>REQ1</RequestId>"), "{body}");
    }
    let (_, body) = sts_error_body("R", ERR_STS_INVALID_PARAMETER_VALUE, Some(&anyhow::anyhow!("own message")));
    assert!(String::from_utf8(body).unwrap().contains("<Message>own message</Message>"), "the message of the error wins");
    let (status, _) = sts_error_body("R", 999, None);
    assert_eq!(status, 500, "an unknown code is an internal error");
    assert!(String::from_utf8(sts_throttled_body("R9")).unwrap().contains("<RequestId>R9</RequestId>"));
}

#[test]
fn authentication_errors_become_sts_errors() {
    for denied in [ERR_SIGNATURE_DOES_NOT_MATCH, ERR_INVALID_ACCESS_KEY_ID, ERR_ACCESS_KEY_DISABLED, ERR_ACCESS_DENIED, ERR_INVALID_DIGEST] {
        assert_eq!(api_to_sts_error(denied), ERR_STS_ACCESS_DENIED, "{denied:?}");
    }
    assert_eq!(api_to_sts_error(ERR_SERVER_NOT_INITIALIZED), ERR_STS_NOT_INITIALIZED);
    assert_eq!(api_to_sts_error(ERR_INTERNAL_ERROR), ERR_STS_INTERNAL_ERROR);
}

#[test]
fn the_parent_user_of_an_openid_login_is_a_file_name_safe_hash_of_subject_and_issuer() {
    let parent = openid_parent_user("alice", "https://idp.example.com/realms/main");
    assert_eq!(parent, "WjMswun6vwqB2F5SOkxiLq-MPwpGiz9p4njNfjXxnWM");
    assert!(parent.len() == 43 && parent.chars().all(|character| character.is_ascii_alphanumeric() || character == '-' || character == '_'), "{parent}");
    assert_eq!(openid_parent_user("", ""), "l7o2S116VAURh_srgrAmF79Ntp0xvJEF_Hy7bwpdctY");
    assert_ne!(openid_parent_user("alice", "a"), openid_parent_user("alice", "b"), "the issuer is part of the identity");
}

#[test]
fn an_expired_token_has_the_code_of_the_api_that_got_it() {
    let expired = s3lite_api::internal::config::identity::openid::err_token_expired();
    assert_eq!(sso_token_err_code(&expired, "AssumeRoleWithClientGrants"), ERR_STS_CLIENT_GRANTS_EXPIRED_TOKEN);
    assert_eq!(sso_token_err_code(&expired, "AssumeRoleWithWebIdentity"), ERR_STS_WEB_IDENTITY_EXPIRED_TOKEN);
    assert_eq!(sso_token_err_code(&anyhow::anyhow!("bad signature"), "AssumeRoleWithWebIdentity"), ERR_STS_INVALID_PARAMETER_VALUE);
}

#[test]
fn credentials_do_not_out_live_their_certificate() {
    let now = Timestamp::now();
    let hour = chrono::Duration::hours(1);
    assert_eq!(cert_expiry(hour, Timestamp(*now + chrono::Duration::days(30)), now), hour, "the configured expiry when the certificate lasts longer");
    let short = cert_expiry(hour, Timestamp(*now + chrono::Duration::minutes(5)), now);
    assert_eq!(short, chrono::Duration::minutes(5), "the time until the certificate expires");
    assert!(cert_expiry(hour, Timestamp(*now - chrono::Duration::minutes(5)), now) < chrono::Duration::zero(), "an expired certificate gives an expired credential");
}

#[test]
fn a_custom_token_login_lasts_the_shorter_of_the_request_and_the_plugin() {
    assert_eq!(custom_token_expiry(None, 3600), 3600);
    assert_eq!(custom_token_expiry(Some(600), 3600), 600);
    assert_eq!(custom_token_expiry(Some(7200), 3600), 3600);
}

#[test]
fn the_source_of_an_ldap_login_is_the_peer_unless_a_trusted_proxy_forwards_it() {
    assert_eq!(get_stsldap_login_peer_addr("10.0.0.7:5555"), "10.0.0.7");
    assert_eq!(get_stsldap_login_peer_addr("garbage"), "garbage");
    assert_eq!(get_stsldap_login_canonical_ip("[::ffff:10.0.0.7]:80"), "10.0.0.7");
    assert_eq!(get_stsldap_login_canonical_ip("2001:db8::1"), "2001:db8::1");
    assert_eq!(get_stsldap_login_canonical_ip("not an ip"), "");

    let state = fresh_iam();
    let mut rest_req = RestReq::new(head("POST", "/", Some(FORM), None).header("x-real-ip", "203.0.113.9").body(Body::empty()).unwrap());
    rest_req.remote = "10.0.0.7:5555".to_string();
    assert_eq!(get_stsldap_login_source_ip(&state.iam, &rest_req), "10.0.0.7", "a header of a peer that is no trusted proxy is ignored");
    assert_eq!(get_stsldap_trusted_proxy_source_ip(&state.iam, &rest_req), "203.0.113.9", "the real IP the proxy sets");
    let rest_req = RestReq::new(head("POST", "/", None, None).header("x-forwarded-for", "198.51.100.1, 10.9.9.9, 203.0.113.9").body(Body::empty()).unwrap());
    assert_eq!(get_stsldap_trusted_proxy_source_ip(&state.iam, &rest_req), "203.0.113.9", "the chain is walked from the right");
    let rest_req = RestReq::new(head("POST", "/", None, None).body(Body::empty()).unwrap());
    assert_eq!(get_stsldap_login_source_ip(&state.iam, &rest_req), "", "no peer, no source");
}

#[test]
fn the_ldap_limiter_throttles_one_source_and_refunds_what_does_not_count() {
    let limiter = new_stsldap_login_rate_limiter(Duration::from_secs(3600), 2, Duration::from_secs(60));
    let mut first = limiter.reserve("192.0.2.1").expect("first attempt");
    let _second = limiter.reserve("192.0.2.1").expect("second attempt");
    assert!(limiter.reserve("192.0.2.1").is_none(), "the burst of the source is used");
    assert!(limiter.reserve("192.0.2.2").is_some(), "another source has its own bucket");
    assert!(limiter.reserve("").is_some(), "an unknown source is not throttled");
    first.cancel();
    assert!(limiter.reserve("192.0.2.1").is_some(), "a cancelled attempt is given back");
}

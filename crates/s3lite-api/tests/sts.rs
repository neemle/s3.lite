//! The STS API (`POST /` on the S3 endpoint) as native handlers: the surface claims the requests of its six flavours (and no
//! others), every flavour answers in the AWS XML error format (missing parameters, bad actions, a server whose IAM is not
//! ready), the form of a request is read once from the query and the body, and the pure parts behind the handlers (error
//! codes, the parent user of an OpenID login, expiries, the source of an LDAP login) are right.
use axum::body::Body;
use s3lite_api::cmd::rest_kit::routes::RouteReq;
use s3lite_api::cmd::rest_kit::{AdminCall, AdminErr, RestReq, isFormContentType, stsFormValues};
use s3lite_api::cmd::*;
use s3lite_time::Timestamp;
use std::time::Duration;
use tower::ServiceExt;

const FORM: &str = "application/x-www-form-urlencoded";
const SIGNED: &str = "AWS4-HMAC-SHA256 Credential=minioadmin/20260101/us-east-1/sts/aws4_request, SignedHeaders=host;x-amz-date, Signature=00";
const V: &str = "Version=2011-06-15";

fn fresh() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

/// A state with an IAM system that has not loaded yet (the state of a server that has just started).
fn fresh_iam() -> &'static AppState {
    let st = fresh();
    *st.iam.iam_sys.write() = Some(std::sync::Arc::new(NewIAMSysWith(AuthCtx::of(st))));
    st
}

/// What a request got: status, headers and body text.
struct Reply {
    status: u16,
    headers: http::HeaderMap,
    body: String,
}

impl Reply {
    fn header(&self, name: &str) -> &str {
        self.headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or_default()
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
    let mut b = http::Request::builder().method(method).uri(uri);
    if let Some(ctype) = ctype {
        b = b.header("content-type", ctype);
    }
    if let Some(auth) = auth {
        b = b.header("authorization", auth);
    }
    b
}

async fn send(st: &'static AppState, method: &str, uri: &str, ctype: Option<&str>, auth: Option<&str>, body: impl Into<Body>) -> Reply {
    let (router, _) = stsRoutes(st);
    let resp = router.oneshot(head(method, uri, ctype, auth).body(body.into()).unwrap()).await.unwrap();
    let (parts, body) = resp.into_parts();
    let body = axum::body::to_bytes(body, 1 << 20).await.unwrap();
    Reply { status: parts.status.as_u16(), headers: parts.headers, body: String::from_utf8_lossy(&body).into_owned() }
}

/// A form post without query.
async fn form(st: &'static AppState, body: &str) -> Reply {
    send(st, "POST", "/", Some(FORM), None, body.to_string()).await
}

/// A post with a query only.
async fn query(st: &'static AppState, uri: &str) -> Reply {
    send(st, "POST", uri, None, None, Body::empty()).await
}

fn claims(method: &str, uri: &str, ctype: Option<&str>, auth: Option<&str>) -> bool {
    let (_router, claim) = stsRoutes(app());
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
    let st = fresh();
    let r = send(st, "GET", "/", Some(FORM), None, Body::empty()).await;
    assert_eq!((r.status, r.header("content-type")), (405, "application/json"), "{}", r.body);
    let r = query(st, "/?Action=AssumeRoleWithClientGrants&Version=2011-06-15").await;
    assert_eq!((r.status, r.header("content-type")), (404, "application/json"), "no token: no route");
    let r = send(st, "POST", "/other", Some(FORM), None, Body::empty()).await;
    assert_eq!(r.status, 404, "{}", r.body);
}

// ---------------------------------------------------------------------------------------------------------------------
// The errors of every flavour, in the STS XML format
// ---------------------------------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn sso_form_without_version_or_with_another_action_is_refused() {
    let st = fresh();
    form(st, "Action=AssumeRoleWithWebIdentity&WebIdentityToken=t").await.assert_sts_error(400, "MissingParameter", "Invalid STS API version , expecting 2011-06-15");
    form(st, "Action=AssumeRoleWithWebIdentity&Version=2012-01-01").await.assert_sts_error(400, "MissingParameter", "Invalid STS API version 2012-01-01");
    form(st, "Action=Nope&Version=2011-06-15").await.assert_sts_error(400, "InvalidParameterValue", "Unsupported action Nope");
    form(st, "Version=2011-06-15").await.assert_sts_error(400, "InvalidParameterValue", "Unsupported action ");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_whose_iam_is_not_ready_answers_503_for_every_login() {
    let st = fresh_iam();
    let logins = [
        "Action=AssumeRoleWithWebIdentity&Version=2011-06-15&WebIdentityToken=t",
        "Action=AssumeRoleWithClientGrants&Version=2011-06-15&Token=t",
        "Action=AssumeRoleWithLDAPIdentity&Version=2011-06-15&LDAPUsername=u&LDAPPassword=p",
    ];
    for body in logins {
        form(st, body).await.assert_sts_error(503, "STSIAMNotInitialized", "IAM sub-system is being initialized");
        query(st, &format!("/?{body}")).await.assert_sts_error(503, "STSIAMNotInitialized", "IAM sub-system is being initialized");
    }
    for uri in ["/?Action=AssumeRoleWithCertificate&Version=2011-06-15", "/?Action=AssumeRoleWithCustomToken&Version=2011-06-15"] {
        query(st, uri).await.assert_sts_error(503, "STSIAMNotInitialized", "IAM sub-system is being initialized");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn ldap_login_needs_a_user_and_a_password() {
    let st = fresh_iam();
    let base = "Action=AssumeRoleWithLDAPIdentity&Version=2011-06-15";
    for extra in ["", "&LDAPUsername=u", "&LDAPPassword=p", "&LDAPUsername=&LDAPPassword=p", "&LDAPUsername=u&LDAPPassword="] {
        form(st, &format!("{base}{extra}")).await.assert_sts_error(400, "MissingParameter", "LDAPUsername and LDAPPassword cannot be empty");
    }
    // a query that has both keys (with an empty password) reaches the handler as well
    query(st, &format!("/?{base}&LDAPUsername=u&LDAPPassword=")).await.assert_sts_error(400, "MissingParameter", "LDAPUsername and LDAPPassword cannot be empty");
}

#[tokio::test(flavor = "multi_thread")]
async fn assume_role_checks_the_version_and_the_action_before_it_reports_the_signature() {
    let st = fresh();
    let signed = |body: &'static str| send(st, "POST", "/", Some(FORM), Some(SIGNED), body);
    signed("Action=AssumeRole").await.assert_sts_error(400, "MissingParameter", "Invalid STS API version , expecting 2011-06-15");
    signed("Action=AssumeRoleWithWebIdentity&Version=2011-06-15").await.assert_sts_error(400, "InvalidParameterValue", "Unsupported action AssumeRoleWithWebIdentity");
    // a valid STS request with a signature that does not verify
    let r = signed("Action=AssumeRole&Version=2011-06-15").await;
    assert_eq!(r.status, 403, "{}", r.body);
    assert!(r.body.contains("<Code>AccessDenied</Code>") || r.body.contains("<Code>STSNotInitialized</Code>"), "{}", r.body);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_form_that_cannot_be_read_is_an_invalid_parameter() {
    let st = fresh();
    form(st, "Action=%zz&Version=2011-06-15").await.assert_sts_error(400, "InvalidParameterValue", "invalid URL escape");
    let huge = format!("Action=AssumeRoleWithWebIdentity&Version=2011-06-15&WebIdentityToken={}", "a".repeat(10 * 1024 * 1024 + 1));
    let r = send(st, "POST", "/", Some(FORM), None, huge).await;
    r.assert_sts_error(400, "InvalidParameterValue", "http: POST too large");
}

// ---------------------------------------------------------------------------------------------------------------------
// The kit calls and the handlers called directly
// ---------------------------------------------------------------------------------------------------------------------

/// A call as the route table would hand it to a handler.
fn call(st: &'static AppState, method: &str, uri: &str, ctype: Option<&str>, body: &str) -> AdminCall {
    let req = head(method, uri, ctype, None).body(Body::from(body.to_string())).unwrap();
    AdminCall { app: st, api: "Test", r: RestReq::new(req), ctx: s3lite_ctx::Ctx::background(), vars: Default::default() }
}

async fn text(AdminErr(resp): AdminErr) -> (u16, String, String) {
    let retry = resp.headers().get("retry-after").and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
    let status = resp.status().as_u16();
    let body = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    (status, String::from_utf8_lossy(&body).into_owned(), retry)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_error_replies_carry_the_code_and_message_of_the_sts_error() {
    let c = call(fresh(), "POST", "/", Some(FORM), "");
    let (status, body, _) = text(c.sts_fail_msg(ErrSTSAccessDenied, "no way")).await;
    assert_eq!(status, 403);
    assert!(body.contains("<Code>AccessDenied</Code>") && body.contains("<Message>no way</Message>"), "{body}");
    let (status, body, _) = text(c.sts_fail_code(ErrSTSAccessDenied)).await;
    assert_eq!(status, 403);
    assert!(body.contains("Generating temporary credentials not allowed for this request."), "the description of the code: {body}");
    let (status, body, retry) = text(c.sts_throttled()).await;
    assert_eq!((status, retry.as_str()), (429, "6"), "{body}");
    assert!(body.contains("<Code>ThrottlingException</Code>") && body.contains("Request throttled, please retry later."), "{body}");
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_body_of_a_form_post_is_read() {
    let mut c = call(fresh(), "POST", "/?Action=A", Some(FORM), "Version=2011-06-15");
    assert_eq!(c.sts_body().await.unwrap(), "Version=2011-06-15");
    let mut c = call(fresh(), "POST", "/?Action=A", Some("application/json"), "{\"Version\":1}");
    assert!(c.sts_body().await.unwrap().is_empty(), "another content type is not a form");
    let mut c = call(fresh(), "POST", "/?Action=A&Version=x", Some(FORM), "Version=2011-06-15&Extra=1");
    let form = c.sts_read_form().await.ok().expect("a form");
    assert_eq!((form.Get("Action"), form.Get("Version"), form.Get("Extra")), ("A".into(), "2011-06-15".into(), "1".into()), "the body wins, the query adds");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_ldap_handler_refuses_an_empty_password_without_the_iam() {
    let st = fresh_iam();
    let handlers = stsAPIHandlers::new(st);
    let mut claims = stsClaims::default();
    let c = call(st, "POST", "/", Some(FORM), "Action=AssumeRoleWithLDAPIdentity&Version=2011-06-15&LDAPUsername=u");
    let (status, body, _) = text(handlers.AssumeRoleWithLDAPIdentity(c, &mut claims).await.err().expect("an error reply")).await;
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("<Code>MissingParameter</Code>"), "{body}");
    assert!(claims.is_empty(), "nothing was granted");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_custom_token_handler_needs_a_ready_iam_first() {
    let st = fresh_iam();
    let mut claims = stsClaims::default();
    let c = call(st, "POST", "/?Action=AssumeRoleWithCustomToken&Version=2011-06-15&Token=t", None, "");
    let (status, body, _) = text(stsAPIHandlers::new(st).AssumeRoleWithCustomToken(c, &mut claims).await.err().expect("an error reply")).await;
    assert_eq!(status, 503, "{body}");
    assert!(body.contains("<Code>STSIAMNotInitialized</Code>"), "{body}");
}

// ---------------------------------------------------------------------------------------------------------------------
// The pure parts
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn a_form_is_the_body_of_a_form_post_and_the_query() {
    assert!(isFormContentType("application/x-www-form-urlencoded"));
    assert!(isFormContentType(" Application/X-WWW-Form-Urlencoded ; charset=utf-8"));
    assert!(!isFormContentType("application/json") && !isFormContentType("multipart/form-data; boundary=x") && !isFormContentType(""));

    let form = stsFormValues("Action=Q&Q=1&Q=2", FORM, b"Action=B&Version=2011-06-15").unwrap();
    assert_eq!(form.Get("Action"), "B", "the body is first");
    assert_eq!(form.Get("Version"), "2011-06-15");
    assert_eq!(form["Q"], ["1", "2"], "the values of a key keep their order");
    assert_eq!(form["Action"], ["B", "Q"], "the query adds its values after those of the body");

    let query_only = stsFormValues("Action=Q", "application/json", b"Action=B").unwrap();
    assert_eq!(query_only.Get("Action"), "Q", "a body that is not a form is not read");
    assert!(stsFormValues("", FORM, b"").unwrap().is_empty());
    assert_eq!(stsFormValues("", FORM, b"a=%41+b&c").unwrap().Get("a"), "A b");
    assert!(stsFormValues("", FORM, b"a=%zz").is_err(), "a malformed escape is an error");
    assert!(stsFormValues("a=%zz", "", b"").is_err(), "in the query as well");
}

#[test]
fn every_sts_error_code_has_its_status_and_wire_code() {
    for (code, status, wire) in [
        (ErrSTSAccessDenied, 403, "AccessDenied"),
        (ErrSTSMissingParameter, 400, "MissingParameter"),
        (ErrSTSInvalidParameterValue, 400, "InvalidParameterValue"),
        (ErrSTSWebIdentityExpiredToken, 400, "ExpiredToken"),
        (ErrSTSClientGrantsExpiredToken, 400, "ExpiredToken"),
        (ErrSTSInvalidClientGrantsToken, 400, "InvalidClientGrantsToken"),
        (ErrSTSMalformedPolicyDocument, 400, "MalformedPolicyDocument"),
        (ErrSTSInsecureConnection, 400, "InsecureConnection"),
        (ErrSTSInvalidClientCertificate, 400, "InvalidClientCertificate"),
        (ErrSTSTooManyIntermediateCAs, 400, "TooManyIntermediateCAs"),
        (ErrSTSNotInitialized, 503, "STSNotInitialized"),
        (ErrSTSIAMNotInitialized, 503, "STSIAMNotInitialized"),
        (ErrSTSUpstreamError, 500, "InternalError"),
        (ErrSTSInternalError, 500, "InternalError"),
    ] {
        let (got, body) = stsErrorBody("REQ1", code, None);
        let body = String::from_utf8(body).unwrap();
        assert_eq!(got, status, "{wire}");
        assert!(body.contains(&format!("<Code>{wire}</Code>")) && body.contains("<RequestId>REQ1</RequestId>"), "{body}");
    }
    let (_, body) = stsErrorBody("R", ErrSTSInvalidParameterValue, Some(&anyhow::anyhow!("own message")));
    assert!(String::from_utf8(body).unwrap().contains("<Message>own message</Message>"), "the message of the error wins");
    let (status, _) = stsErrorBody("R", 999, None);
    assert_eq!(status, 500, "an unknown code is an internal error");
    assert!(String::from_utf8(stsThrottledBody("R9")).unwrap().contains("<RequestId>R9</RequestId>"));
}

#[test]
fn authentication_errors_become_sts_errors() {
    for denied in [ErrSignatureDoesNotMatch, ErrInvalidAccessKeyID, ErrAccessKeyDisabled, ErrAccessDenied, ErrInvalidDigest] {
        assert_eq!(apiToSTSError(denied), ErrSTSAccessDenied, "{denied:?}");
    }
    assert_eq!(apiToSTSError(ErrServerNotInitialized), ErrSTSNotInitialized);
    assert_eq!(apiToSTSError(ErrInternalError), ErrSTSInternalError);
}

#[test]
fn the_parent_user_of_an_openid_login_is_a_file_name_safe_hash_of_subject_and_issuer() {
    let parent = openidParentUser("alice", "https://idp.example.com/realms/main");
    assert_eq!(parent, "WjMswun6vwqB2F5SOkxiLq-MPwpGiz9p4njNfjXxnWM");
    assert!(parent.len() == 43 && parent.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'), "{parent}");
    assert_eq!(openidParentUser("", ""), "l7o2S116VAURh_srgrAmF79Ntp0xvJEF_Hy7bwpdctY");
    assert_ne!(openidParentUser("alice", "a"), openidParentUser("alice", "b"), "the issuer is part of the identity");
}

#[test]
fn an_expired_token_has_the_code_of_the_api_that_got_it() {
    let expired = s3lite_api::internal::config::identity::openid::ErrTokenExpired();
    assert_eq!(ssoTokenErrCode(&expired, "AssumeRoleWithClientGrants"), ErrSTSClientGrantsExpiredToken);
    assert_eq!(ssoTokenErrCode(&expired, "AssumeRoleWithWebIdentity"), ErrSTSWebIdentityExpiredToken);
    assert_eq!(ssoTokenErrCode(&anyhow::anyhow!("bad signature"), "AssumeRoleWithWebIdentity"), ErrSTSInvalidParameterValue);
}

#[test]
fn credentials_do_not_out_live_their_certificate() {
    let now = Timestamp::now();
    let hour = chrono::Duration::hours(1);
    assert_eq!(certExpiry(hour, Timestamp(*now + chrono::Duration::days(30)), now), hour, "the configured expiry when the certificate lasts longer");
    let short = certExpiry(hour, Timestamp(*now + chrono::Duration::minutes(5)), now);
    assert_eq!(short, chrono::Duration::minutes(5), "the time until the certificate expires");
    assert!(certExpiry(hour, Timestamp(*now - chrono::Duration::minutes(5)), now) < chrono::Duration::zero(), "an expired certificate gives an expired credential");
}

#[test]
fn a_custom_token_login_lasts_the_shorter_of_the_request_and_the_plugin() {
    assert_eq!(customTokenExpiry(None, 3600), 3600);
    assert_eq!(customTokenExpiry(Some(600), 3600), 600);
    assert_eq!(customTokenExpiry(Some(7200), 3600), 3600);
}

#[test]
fn the_source_of_an_ldap_login_is_the_peer_unless_a_trusted_proxy_forwards_it() {
    assert_eq!(getSTSLDAPLoginPeerAddr("10.0.0.7:5555"), "10.0.0.7");
    assert_eq!(getSTSLDAPLoginPeerAddr("garbage"), "garbage");
    assert_eq!(getSTSLDAPLoginCanonicalIP("[::ffff:10.0.0.7]:80"), "10.0.0.7");
    assert_eq!(getSTSLDAPLoginCanonicalIP("2001:db8::1"), "2001:db8::1");
    assert_eq!(getSTSLDAPLoginCanonicalIP("not an ip"), "");

    let st = fresh_iam();
    let mut r = RestReq::new(head("POST", "/", Some(FORM), None).header("x-real-ip", "203.0.113.9").body(Body::empty()).unwrap());
    r.remote = "10.0.0.7:5555".to_string();
    assert_eq!(getSTSLDAPLoginSourceIP(&st.iam, &r), "10.0.0.7", "a header of a peer that is no trusted proxy is ignored");
    assert_eq!(getSTSLDAPTrustedProxySourceIP(&st.iam, &r), "203.0.113.9", "the real IP the proxy sets");
    let r = RestReq::new(head("POST", "/", None, None).header("x-forwarded-for", "198.51.100.1, 10.9.9.9, 203.0.113.9").body(Body::empty()).unwrap());
    assert_eq!(getSTSLDAPTrustedProxySourceIP(&st.iam, &r), "203.0.113.9", "the chain is walked from the right");
    let r = RestReq::new(head("POST", "/", None, None).body(Body::empty()).unwrap());
    assert_eq!(getSTSLDAPLoginSourceIP(&st.iam, &r), "", "no peer, no source");
}

#[test]
fn the_ldap_limiter_throttles_one_source_and_refunds_what_does_not_count() {
    let limiter = newSTSLDAPLoginRateLimiter(Duration::from_secs(3600), 2, Duration::from_secs(60));
    let mut first = limiter.Reserve("192.0.2.1").expect("first attempt");
    let _second = limiter.Reserve("192.0.2.1").expect("second attempt");
    assert!(limiter.Reserve("192.0.2.1").is_none(), "the burst of the source is used");
    assert!(limiter.Reserve("192.0.2.2").is_some(), "another source has its own bucket");
    assert!(limiter.Reserve("").is_some(), "an unknown source is not throttled");
    first.Cancel();
    assert!(limiter.Reserve("192.0.2.1").is_some(), "a cancelled attempt is given back");
}

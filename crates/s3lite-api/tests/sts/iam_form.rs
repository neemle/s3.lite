use s3lite_api::cmd::*;
use axum::body::Body;
use s3lite_api::cmd::rest_kit::routes::RouteReq;
use s3lite_api::cmd::rest_kit::{AdminCall, AdminErr, RestReq, is_form_content_type, sts_form_values};
use s3lite_time::Timestamp;
use std::time::Duration;
use tower::ServiceExt;
use crate::constants::{FORM, SIGNED};
use crate::reply::Reply;

fn fresh() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

/// A state with an IAM system that has not loaded yet (the state of a server that has just started).
pub(super) fn fresh_iam() -> &'static AppState {
    let state = fresh();
    *state.iam.iam_sys.write() = Some(new_iam_handle(AuthCtx::of(state)));
    state
}

pub(super) fn head(method: &str, uri: &str, ctype: Option<&str>, auth: Option<&str>) -> http::request::Builder {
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

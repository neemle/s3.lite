//! What limits and shapes the STS logins: the throttling of the LDAP logins per source, the source address behind trusted proxies,
//! the session policy of a request, the error codes of a failed authentication, and a server whose IAM did not start.
use s3lite_services::cmd::iam_system;
use super::server::{Reply, TestServer};
use crate::cmd::rest_kit::RestReq;
use anyhow::anyhow;
use crate::cmd::peer_rest_server::reply;
use crate::cmd::sts_errors::{
    ERR_STS_ACCESS_DENIED, ERR_STS_CLIENT_GRANTS_EXPIRED_TOKEN, ERR_STS_INTERNAL_ERROR,
    ERR_STS_INVALID_PARAMETER_VALUE, ERR_STS_NOT_INITIALIZED, ERR_STS_WEB_IDENTITY_EXPIRED_TOKEN,
    sts_error_body, sts_throttled_body,
};
use crate::cmd::sts_handlers::{
    CLIENT_GRANTS, STS_LDAP_LOGIN_BURST, WEB_IDENTITY, api_to_sts_error, cert_expiry,
    custom_token_expiry, get_stsldap_login_source_ip, new_stsldap_login_key_limiter_set,
    sso_token_err_code,
};
use s3lite_config::internal::config;
use s3lite_policy::domain::policy;
use s3lite_ports::hubs::iam::IdentityProviderSettings;
use s3lite_services::cmd::{AuthPorts, IamStoreSlots, PoolDecommissionControl, SrDepsPorts, TierLookup};
use s3lite_types::reloc::api_errors::{
    ERR_ACCESS_DENIED, ERR_ACCESS_KEY_DISABLED, ERR_INTERNAL_ERROR, ERR_INVALID_ACCESS_KEY_ID,
    ERR_SERVER_NOT_INITIALIZED, ERR_SIGNATURE_DOES_NOT_MATCH,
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
use crate::internal::config::identity::openid;
use s3lite_testkit::ldap_server::fake::{Out, Server as LdapServer};
use s3lite_testkit::ldap_server::standard_directory::{self, GROUPS, PEOPLE, SVC_DN, SVC_PW};

const TRUSTED_PROXIES: &str = "10.0.0.0/8,192.168.1.5";

fn identity_line(directory: &LdapServer) -> String {
    format!(
        "identity_ldap server_addr={} server_insecure=on lookup_bind_dn=\"{SVC_DN}\" lookup_bind_password={SVC_PW} user_dn_search_base_dn=\"{PEOPLE}\" user_dn_search_filter=\"(uid=%s)\" \
         group_search_base_dn=\"{GROUPS}\" group_search_filter=\"(&(objectClass=groupOfNames)(member=%d))\" sts_trusted_proxies={TRUSTED_PROXIES}",
        directory.addr()
    )
}

async fn start_with_ldap(tag: &str) -> (TestServer, LdapServer) {
    let directory = LdapServer::dir(standard_directory::standard());
    let server = TestServer::start_configured(tag, &[identity_line(&directory)]).await;
    (server, directory)
}

fn request_from(remote: &str, headers: &[(&str, &str)]) -> RestReq {
    let mut metadata = crate::internal::http::ConnMeta::detached();
    metadata.remote = remote.to_string();
    let mut builder = http::Request::builder().method("POST").uri("/");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let mut request = builder.body(axum::body::Body::empty()).unwrap();
    request.extensions_mut().insert(metadata);
    RestReq::new(request)
}

fn wrong_password_form() -> &'static str {
    "Action=AssumeRoleWithLDAPIdentity&Version=2011-06-15&LDAPUsername=alice&LDAPPassword=wrong"
}

fn is_throttled(reply: &Reply) -> bool {
    reply.status == 429 && reply.text().contains("ThrottlingException")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_source_of_a_login_is_its_peer_unless_a_trusted_proxy_names_the_client() {
    let (server, _directory) = start_with_ldap("sts-source").await;
    let source = |remote: &str, headers: &[(&str, &str)]| get_stsldap_login_source_ip(&server.app.iam, &request_from(remote, headers));
    assert_eq!(source("198.51.100.4:4000", &[]), "198.51.100.4");
    assert_eq!(source("198.51.100.4:4000", &[("x-real-ip", "203.0.113.9")]), "198.51.100.4", "a peer that is no proxy is not believed");
    assert_eq!(source("10.1.1.1:80", &[("x-real-ip", "203.0.113.9")]), "203.0.113.9");
    assert_eq!(source("10.1.1.1:80", &[("x-forwarded-for", "203.0.113.5, 10.2.2.2")]), "203.0.113.5");
    assert_eq!(source("10.1.1.1:80", &[("x-forwarded-for", "198.51.100.1, 203.0.113.5")]), "203.0.113.5", "the right-most address that is no proxy");
    assert_eq!(source("10.1.1.1:80", &[("x-forwarded-for", "10.3.3.3, 10.2.2.2")]), "10.1.1.1", "a chain of proxies only names the peer");
    assert_eq!(source("10.1.1.1:80", &[("x-forwarded-for", "not an address")]), "10.1.1.1");
    assert_eq!(source("10.1.1.1:80", &[("x-real-ip", "not an address"), ("x-forwarded-for", "203.0.113.7")]), "203.0.113.7");
    assert_eq!(source("[2001:db8::1]:443", &[]), "2001:db8::1");
    assert_eq!(source("peer-without-address", &[]), "peer-without-address");
    assert_eq!(source("", &[]), "");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_failed_logins_of_one_source_are_throttled_and_other_sources_are_not() {
    let (server, _directory) = start_with_ldap("sts-throttle").await;
    for attempt in 0..STS_LDAP_LOGIN_BURST {
        let reply = server.send_unsigned_sts_from(wrong_password_form(), "192.0.2.7:5000", &[]).await;
        assert_eq!(reply.status, 400, "attempt {attempt}: {}", reply.text());
    }
    let throttled = server.send_unsigned_sts_from(wrong_password_form(), "192.0.2.7:5001", &[]).await;
    assert!(is_throttled(&throttled), "{} {}", throttled.status, throttled.text());
    let other = server.send_unsigned_sts_from(wrong_password_form(), "192.0.2.8:5000", &[]).await;
    assert_eq!(other.status, 400, "another source has its own budget: {}", other.text());
    let behind_proxy = server.send_unsigned_sts_from(wrong_password_form(), "10.9.9.9:80", &[("x-real-ip", "192.0.2.7")]).await;
    assert!(is_throttled(&behind_proxy), "a trusted proxy passes the client address on: {}", behind_proxy.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_login_that_the_directory_could_not_answer_does_not_count_against_the_source() {
    let (server, _directory) = start_with_ldap("sts-upstream").await;
    let closing = LdapServer::plain(|_| vec![Out::Close]);
    let mut config = server.app.iam.iam_sys.ldap_config().read().clone();
    config.ldap.server_addr = closing.addr();
    *server.app.iam.iam_sys.ldap_config().write() = config;
    for attempt in 0..(STS_LDAP_LOGIN_BURST + 2) {
        let reply = server.send_unsigned_sts_from(wrong_password_form(), "192.0.2.20:5000", &[]).await;
        assert!(!is_throttled(&reply), "attempt {attempt}: {}", reply.text());
        assert_eq!(reply.status, 500, "attempt {attempt}: {}", reply.text());
    }
}

fn session_policy_form(policy: &str) -> String {
    format!("Action=AssumeRole&Version=2011-06-15&Policy={}", percent_encoding::utf8_percent_encode(policy, percent_encoding::NON_ALPHANUMERIC))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_policy_is_checked_for_its_size_and_the_revocation_type_is_kept() {
    let server = TestServer::start("sts-session-policy").await;
    let send = |form: String| server.send_sts(server.call("POST", "/").body(form).for_service("sts", "application/x-www-form-urlencoded"));
    let no_version = send(session_policy_form(r#"{"Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#)).await;
    assert_eq!(no_version.status, 200, "a policy without a version is the policy of the current version: {}", no_version.text());
    let statements = (0..30).map(|index| format!(r#"{{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::bucket-{index}-with-a-name-that-makes-the-policy-long/*"]}}"#)).collect::<Vec<_>>().join(",");
    let too_large = send(session_policy_form(&format!(r#"{{"Version":"2012-10-17","Statement":[{statements}]}}"#))).await;
    assert_eq!(too_large.status, 400, "{}", too_large.text());
    let revoke = send(format!("{}&TokenRevokeType=ldap", session_policy_form(r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#))).await;
    assert_eq!(revoke.status, 200, "{}", revoke.text());
}

#[test]
fn a_failed_authentication_is_an_sts_error_by_what_failed() {
    for code in [ERR_SIGNATURE_DOES_NOT_MATCH, ERR_INVALID_ACCESS_KEY_ID, ERR_ACCESS_KEY_DISABLED] {
        assert_eq!(api_to_sts_error(code), ERR_STS_ACCESS_DENIED);
    }
    assert_eq!(api_to_sts_error(ERR_SERVER_NOT_INITIALIZED), ERR_STS_NOT_INITIALIZED);
    assert_eq!(api_to_sts_error(ERR_INTERNAL_ERROR), ERR_STS_INTERNAL_ERROR);
    assert_eq!(api_to_sts_error(ERR_ACCESS_DENIED), ERR_STS_ACCESS_DENIED);
}

#[test]
fn an_expired_token_has_the_code_of_the_api_it_was_sent_to() {
    let expired = openid::err_token_expired();
    assert_eq!(sso_token_err_code(&expired, CLIENT_GRANTS), ERR_STS_CLIENT_GRANTS_EXPIRED_TOKEN);
    assert_eq!(sso_token_err_code(&expired, WEB_IDENTITY), ERR_STS_WEB_IDENTITY_EXPIRED_TOKEN);
    assert_eq!(sso_token_err_code(&anyhow::anyhow!("signature is invalid"), WEB_IDENTITY), ERR_STS_INVALID_PARAMETER_VALUE);
}

#[test]
fn the_expiry_of_credentials_follows_the_request_the_plugin_and_the_certificate() {
    assert_eq!(custom_token_expiry(None, 3600), 3600);
    assert_eq!(custom_token_expiry(Some(900), 3600), 900);
    assert_eq!(custom_token_expiry(Some(99_999), 3600), 3600);
    let now = s3lite_time::Timestamp::now();
    let in_ten_minutes = s3lite_time::Timestamp(now.0 + chrono::Duration::minutes(10));
    assert_eq!(cert_expiry(chrono::Duration::hours(1), in_ten_minutes, now), chrono::Duration::minutes(10), "the credentials do not outlive the certificate");
    assert_eq!(cert_expiry(chrono::Duration::minutes(5), in_ten_minutes, now), chrono::Duration::minutes(5));
}

#[test]
fn a_throttled_login_is_answered_in_the_format_of_sts() {
    let body = String::from_utf8(sts_throttled_body("REQ1")).unwrap();
    assert!(body.contains("<Code>ThrottlingException</Code>") && body.contains("Request throttled, please retry later.") && body.contains("<RequestId>REQ1</RequestId>"), "{body}");
    let (status, unknown) = sts_error_body("REQ2", 9999, None);
    assert_eq!(status, 500, "an unknown code is an internal error: {}", String::from_utf8_lossy(&unknown));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_whose_iam_did_not_start_refuses_every_login_with_its_reason() {
    let (server, _directory) = start_with_ldap("sts-no-iam").await;
    let saved = iam_system(&server.app.iam).store.write().take();
    let cases = [
        ("assume role", "Action=AssumeRole&Version=2011-06-15"),
        ("ldap", "Action=AssumeRoleWithLDAPIdentity&Version=2011-06-15&LDAPUsername=alice&LDAPPassword=alicepw"),
        ("web identity", "Action=AssumeRoleWithWebIdentity&Version=2011-06-15&WebIdentityToken=a.b.c"),
    ];
    for (what, form) in cases {
        let reply = if what == "assume role" { server.send_sts(server.call("POST", "/").body(form).for_service("sts", "application/x-www-form-urlencoded")).await } else { server.send_unsigned_sts(form).await };
        assert_eq!(reply.status, 503, "{what}: {}", reply.text());
        assert!(reply.text().contains("IAM sub-system is being initialized"), "{what}: {}", reply.text());
    }
    let custom = server.send_unsigned_sts_query("Action=AssumeRoleWithCustomToken&Version=2011-06-15&Token=t&RoleArn=arn:minio:iam:::role/x", None).await;
    assert_eq!(custom.status, 503, "{}", custom.text());
    *iam_system(&server.app.iam).store.write() = saved;
    assert_eq!(server.send_sts(server.call("POST", "/").body("Action=AssumeRole&Version=2011-06-15").for_service("sts", "application/x-www-form-urlencoded")).await.status, 200);
}

#[test]
fn a_clock_that_went_backwards_refills_nothing_and_the_refill_goes_on_from_the_earlier_time() {
    let limiter = new_stsldap_login_key_limiter_set(std::time::Duration::from_secs(10), 5, std::time::Duration::from_secs(60));
    let now = s3lite_time::Timestamp::now();
    let seconds_from = |start: s3lite_time::Timestamp, seconds: i64| s3lite_time::Timestamp(start.0 + chrono::Duration::seconds(seconds));
    let mut entries = limiter.mu.lock();
    let entry = limiter.entry_locked(&mut entries, now, "198.51.100.1");
    entry.tokens = 2.0;
    let earlier = seconds_from(now, -30);
    limiter.refill_locked(earlier, entry);
    assert_eq!((entry.tokens, entry.last_refill), (2.0, earlier), "the time before the last refill adds no tokens");
    limiter.refill_locked(seconds_from(earlier, 20), entry);
    assert_eq!(entry.tokens, 4.0, "two refill periods later two tokens are back");
}

//! The Keycloak vendor provider: client-credentials login, user lookup and the token refresh on 401.
use crate::common::{cfg, clean, client};
use crate::idp::Idp;
use s3lite_idp::internal::config::identity::openid::{self, provider};
use serde_json::json;

async fn setup(vendor: &str, realm: &str) -> (Idp, openid::Config, String) {
    setup_on(Idp::start(), vendor, realm).await
}

async fn setup_on(idp: Idp, vendor: &str, realm: &str) -> (Idp, openid::Config, String) {
    let kc = if vendor.is_empty() {
        String::new()
    } else {
        format!(" vendor={vendor} keycloak_admin_url={}/admin keycloak_realm={realm}", idp.srv.base())
    };
    let line = format!("identity_openid config_url={} client_id=cid client_secret=sec role_policy=rw{kc}", idp.config_url());
    let mut test_cfg = cfg(&[&line]);
    let config = openid::lookup_config(&mut test_cfg, Some(client()), None, "us-east-1").await.unwrap();
    let arn = config.provider_cfgs["_"].get_role_arn();
    (idp, config, arn)
}

#[tokio::test]
async fn the_first_lookup_logs_in_with_the_client_credentials_and_reads_the_user() {
    let _e = clean();
    let (idp, config, arn) = setup("keycloak", "myrealm").await;
    assert!(config.provider_enabled());
    let mut off = config.duplicate();
    off.enabled = false;
    assert!(!off.provider_enabled(), "a disabled configuration has no vendor provider in use");
    let user = config.lookup_user(&arn, "u1").await.unwrap();
    assert_eq!((user.id.as_str(), user.name.as_str(), user.enabled), ("u1", "alice", true));

    let login = &idp.srv.requests_to("/token")[0];
    assert_eq!(login.header("content-type"), Some("application/x-www-form-urlencoded"));
    let body = String::from_utf8(login.body.clone()).unwrap();
    for part in ["client_id=cid", "client_secret=sec", "grant_type=client_credentials"] {
        assert!(body.split('&').any(|item| item == part), "{part} in {body}");
    }
    let read = idp.srv.requests_to("/admin/realms/myrealm/users/u1");
    assert_eq!(read.len(), 1);
    assert_eq!(read[0].header("authorization"), Some("Bearer kc-token-1"));
}

#[tokio::test]
async fn an_unknown_user_is_returned_disabled() {
    let _e = clean();
    let (_idp, config, arn) = setup("keycloak", "myrealm").await;
    let user = config.lookup_user(&arn, "missing").await.unwrap();
    assert_eq!((user.id.as_str(), user.enabled), ("missing", false));
}

#[tokio::test]
async fn a_rejected_token_is_refreshed_once_and_the_lookup_retried() {
    let _e = clean();
    let (idp, config, arn) = setup("keycloak", "myrealm").await;
    config.lookup_user(&arn, "u1").await.unwrap();
    // the realm rotates its token: the cached one now gets a 401
    {
        let mut state = idp.state.lock().unwrap();
        state.kc_token = "kc-token-2".into();
        state.kc_valid_token = "kc-token-2".into();
        state.kc_user = json!({"id": "u1", "username": "alice2", "enabled": true});
    }
    let user = config.lookup_user(&arn, "u1").await.unwrap();
    assert_eq!(user.name, "alice2");
    assert_eq!(idp.srv.requests_to("/token").len(), 2);
    let auth: Vec<_> = idp.srv.requests_to("/admin/realms/myrealm/users/u1").iter().map(|requests_to| requests_to.header("authorization").unwrap().to_string()).collect();
    assert_eq!(auth, vec!["Bearer kc-token-1", "Bearer kc-token-1", "Bearer kc-token-2"]);

    // a login that keeps producing a rejected token surfaces the 401 instead of looping
    idp.state.lock().unwrap().kc_valid_token = "never".into();
    let error = config.lookup_user(&arn, "u1").await.unwrap_err();
    assert!(provider::is_err_access_token_expired(&error), "{error}");
}

async fn provider_error(idp: &Idp, settings: &str) -> String {
    let line = format!("identity_openid config_url={} client_id=cid client_secret=s role_policy=rw vendor=keycloak {settings}", idp.config_url());
    let mut test_cfg = cfg(&[&line]);
    openid::lookup_config(&mut test_cfg, Some(client()), None, "").await.err().expect("the provider must be refused").to_string()
}

#[tokio::test]
async fn the_provider_needs_an_admin_url_a_token_endpoint_and_defaults_the_realm() {
    let _e = clean();
    let idp = Idp::start();
    assert_eq!(provider_error(&idp, "").await, "Admin URL cannot be empty");
    assert!(provider_error(&idp, "keycloak_admin_url=::bad").await.contains("Unable to parse the adminURL ::bad"));
    assert!(provider_error(&idp, "keycloak_admin_url=mailto:ops@example.org").await.contains("not a hierarchical URL"));
    idp.state.lock().unwrap().token_endpoint = Some(String::new());
    assert_eq!(provider_error(&idp, &format!("keycloak_admin_url={}/admin", idp.srv.base())).await, "missing OpenID token endpoint");
    idp.state.lock().unwrap().token_endpoint = None;

    // no realm: the master realm
    let (idp, config, arn) = setup("keycloak", "").await;
    config.lookup_user(&arn, "u1").await.unwrap();
    assert_eq!(idp.srv.requests_to("/admin/realms/master/users/u1").len(), 1, "realm defaults to master");
}

#[tokio::test]
async fn user_ids_cannot_leave_the_users_directory_of_the_realm() {
    let _e = clean();
    let (idp, config, arn) = setup("keycloak", "myrealm").await;
    for (user_id, path) in [
        ("plain", "/admin/realms/myrealm/users/plain"),
        ("a/b", "/admin/realms/myrealm/users/a%2Fb"),
        ("./x//y", "/admin/realms/myrealm/users/.%2Fx%2F%2Fy"),
        ("../other", "/admin/realms/myrealm/users/..%2Fother"),
        ("../../../../../../root", "/admin/realms/myrealm/users/..%2F..%2F..%2F..%2F..%2F..%2Froot"),
    ] {
        config.lookup_user(&arn, user_id).await.unwrap();
        assert_eq!(idp.srv.requests().last().unwrap().path(), path, "user id {user_id:?}");
    }
    let request_count = idp.srv.requests().len();
    let error = config.lookup_user(&arn, "").await.unwrap_err();
    assert_eq!(error.to_string(), "Invalid Keycloak user ID");
    assert_eq!(idp.srv.requests().len(), request_count);
}

#[tokio::test]
async fn partial_content_is_a_user_and_other_statuses_fail_the_lookup() {
    let _e = clean();
    let (_idp, config, arn) = setup("keycloak", "myrealm").await;
    assert_eq!(config.lookup_user(&arn, "partial").await.unwrap().name, "alice");
    // a user record that is not a record
    _idp.state.lock().unwrap().kc_user = json!("garbage");
    assert!(config.lookup_user(&arn, "u1").await.is_err());
    let (_idp, boom, arn) = setup("keycloak", "boom").await;
    let error = boom.lookup_user(&arn, "u1").await.unwrap_err().to_string();
    assert_eq!(error, "Unable to lookup - keycloak user lookup returned 500 Internal Server Error");
}

#[tokio::test]
async fn an_unreachable_admin_api_fails_the_lookup() {
    let _e = clean();
    let idp = Idp::start();
    let line = format!("identity_openid config_url={} client_id=cid client_secret=sec role_policy=rw vendor=keycloak keycloak_admin_url=http://127.0.0.1:1/admin", idp.config_url());
    let mut test_cfg = cfg(&[&line]);
    let config = openid::lookup_config(&mut test_cfg, Some(client()), None, "us-east-1").await.unwrap();
    let arn = config.provider_cfgs["_"].get_role_arn();
    assert!(config.lookup_user(&arn, "u1").await.is_err());
    assert_eq!(idp.srv.requests_to("/token").len(), 1, "the login worked, the directory is the problem");
}

#[tokio::test]
async fn a_failing_login_fails_the_lookup() {
    let _e = clean();
    let (idp, config, arn) = setup("keycloak", "myrealm").await;
    // the token endpoint answers something that is not an access token document
    idp.state.lock().unwrap().kc_login_body = Some("not json".into());
    assert!(config.lookup_user(&arn, "u1").await.is_err());
    // the token endpoint is down: nothing to log in at
    let idp = Idp::start();
    idp.state.lock().unwrap().token_endpoint = Some("http://127.0.0.1:1/token".into());
    let (_idp, config, arn) = setup_on(idp, "keycloak", "myrealm").await;
    assert!(config.lookup_user(&arn, "u1").await.is_err());
}

#[tokio::test]
async fn an_unsupported_vendor_fails_the_lookup_and_no_vendor_means_always_enabled_users() {
    let _e = clean();
    let idp = Idp::start();
    let line = format!("identity_openid config_url={} client_id=cid client_secret=s role_policy=rw vendor=acme", idp.config_url());
    let mut test_cfg = cfg(&[&line]);
    let error = openid::lookup_config(&mut test_cfg, Some(client()), None, "").await.err().unwrap().to_string();
    assert!(error.contains("Unsupported vendor"), "{error}");

    let (idp, config, _arn) = setup("", "").await;
    assert!(!config.provider_enabled());
    let user = config.lookup_user("arn:not:one", "someone").await.unwrap();
    assert_eq!((user.id.as_str(), user.enabled), ("someone", true));
    assert!(idp.srv.requests_to("/token").is_empty());
}

//! The Keycloak vendor provider: client-credentials login, user lookup and the token refresh on 401.
use crate::common::{cfg, clean, client};
use crate::idp::Idp;
use s3lite_idp::internal::config::identity::openid::{self, provider};
use serde_json::json;

async fn setup(vendor: &str, realm: &str) -> (Idp, openid::Config, String) {
    let idp = Idp::start();
    let kc = if vendor.is_empty() {
        String::new()
    } else {
        format!(" vendor={vendor} keycloak_admin_url={}/admin keycloak_realm={realm}", idp.srv.base())
    };
    let line = format!("identity_openid config_url={} client_id=cid client_secret=sec role_policy=rw{kc}", idp.config_url());
    let mut c = cfg(&[&line]);
    let o = openid::lookup_config(&mut c, Some(client()), None, "us-east-1").await.unwrap();
    let arn = o.provider_cfgs["_"].get_role_arn();
    (idp, o, arn)
}

#[tokio::test]
async fn the_first_lookup_logs_in_with_the_client_credentials_and_reads_the_user() {
    let _e = clean();
    let (idp, o, arn) = setup("keycloak", "myrealm").await;
    assert!(o.provider_enabled());
    let u = o.lookup_user(&arn, "u1").await.unwrap();
    assert_eq!((u.id.as_str(), u.name.as_str(), u.enabled), ("u1", "alice", true));

    let login = &idp.srv.requests_to("/token")[0];
    assert_eq!(login.header("content-type"), Some("application/x-www-form-urlencoded"));
    let body = String::from_utf8(login.body.clone()).unwrap();
    for part in ["client_id=cid", "client_secret=sec", "grant_type=client_credentials"] {
        assert!(body.split('&').any(|p| p == part), "{part} in {body}");
    }
    let read = idp.srv.requests_to("/admin/realms/myrealm/users/u1");
    assert_eq!(read.len(), 1);
    assert_eq!(read[0].header("authorization"), Some("Bearer kc-token-1"));
}

#[tokio::test]
async fn an_unknown_user_is_returned_disabled() {
    let _e = clean();
    let (_idp, o, arn) = setup("keycloak", "myrealm").await;
    let u = o.lookup_user(&arn, "missing").await.unwrap();
    assert_eq!((u.id.as_str(), u.enabled), ("missing", false));
}

#[tokio::test]
async fn a_rejected_token_is_refreshed_once_and_the_lookup_retried() {
    let _e = clean();
    let (idp, o, arn) = setup("keycloak", "myrealm").await;
    o.lookup_user(&arn, "u1").await.unwrap();
    // the realm rotates its token: the cached one now gets a 401
    {
        let mut s = idp.state.lock().unwrap();
        s.kc_token = "kc-token-2".into();
        s.kc_valid_token = "kc-token-2".into();
        s.kc_user = json!({"id": "u1", "username": "alice2", "enabled": true});
    }
    let u = o.lookup_user(&arn, "u1").await.unwrap();
    assert_eq!(u.name, "alice2");
    assert_eq!(idp.srv.requests_to("/token").len(), 2);
    let auth: Vec<_> = idp.srv.requests_to("/admin/realms/myrealm/users/u1").iter().map(|r| r.header("authorization").unwrap().to_string()).collect();
    assert_eq!(auth, vec!["Bearer kc-token-1", "Bearer kc-token-1", "Bearer kc-token-2"]);

    // a login that keeps producing a rejected token surfaces the 401 instead of looping
    idp.state.lock().unwrap().kc_valid_token = "never".into();
    let e = o.lookup_user(&arn, "u1").await.unwrap_err();
    assert!(provider::is_err_access_token_expired(&e), "{e}");
}

#[tokio::test]
async fn the_provider_needs_an_admin_url_a_token_endpoint_and_defaults_the_realm() {
    let _e = clean();
    let e = |options: Vec<provider::Option_>| provider::key_cloak(options).err().unwrap().to_string();
    assert_eq!(e(vec![]), "Admin URL cannot be empty");
    assert!(e(vec![provider::with_admin_url("::bad".into())]).contains("Unable to parse the adminURL"));
    assert_eq!(e(vec![provider::with_admin_url("http://127.0.0.1:1".into())]), "missing OpenID token endpoint");

    let idp = Idp::start();
    let p = provider::key_cloak(vec![
        provider::with_admin_url(format!("{}/admin", idp.srv.base())),
        provider::with_open_id_config(provider::DiscoveryDoc { token_endpoint: format!("{}/token", idp.srv.base()), ..Default::default() }),
        provider::with_transport(Some(client())),
    ])
    .unwrap();
    p.login_with_client_id("c", "s").await.unwrap();
    p.lookup_user("u1").await.unwrap();
    assert_eq!(idp.srv.requests_to("/admin/realms/master/users/u1").len(), 1, "realm defaults to master");
}

#[tokio::test]
async fn an_unsupported_vendor_fails_the_lookup_and_no_vendor_means_always_enabled_users() {
    let _e = clean();
    let idp = Idp::start();
    let line = format!("identity_openid config_url={} client_id=cid client_secret=s role_policy=rw vendor=acme", idp.config_url());
    let mut c = cfg(&[&line]);
    let e = openid::lookup_config(&mut c, Some(client()), None, "").await.err().unwrap().to_string();
    assert!(e.contains("Unsupported vendor"), "{e}");

    let (idp, o, _arn) = setup("", "").await;
    assert!(!o.provider_enabled());
    let u = o.lookup_user("arn:not:one", "someone").await.unwrap();
    assert_eq!((u.id.as_str(), u.enabled), ("someone", true));
    assert!(idp.srv.requests_to("/token").is_empty());
}

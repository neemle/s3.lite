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
    let o = openid::LookupConfig(&mut c, Some(client()), None, "us-east-1").await.unwrap();
    let arn = o.ProviderCfgs["_"].GetRoleArn();
    (idp, o, arn)
}

#[tokio::test]
async fn the_first_lookup_logs_in_with_the_client_credentials_and_reads_the_user() {
    let _e = clean();
    let (idp, o, arn) = setup("keycloak", "myrealm").await;
    assert!(o.ProviderEnabled());
    let u = o.LookupUser(&arn, "u1").await.unwrap();
    assert_eq!((u.ID.as_str(), u.Name.as_str(), u.Enabled), ("u1", "alice", true));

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
    let u = o.LookupUser(&arn, "missing").await.unwrap();
    assert_eq!((u.ID.as_str(), u.Enabled), ("missing", false));
}

#[tokio::test]
async fn a_rejected_token_is_refreshed_once_and_the_lookup_retried() {
    let _e = clean();
    let (idp, o, arn) = setup("keycloak", "myrealm").await;
    o.LookupUser(&arn, "u1").await.unwrap();
    // the realm rotates its token: the cached one now gets a 401
    {
        let mut s = idp.state.lock().unwrap();
        s.kc_token = "kc-token-2".into();
        s.kc_valid_token = "kc-token-2".into();
        s.kc_user = json!({"id": "u1", "username": "alice2", "enabled": true});
    }
    let u = o.LookupUser(&arn, "u1").await.unwrap();
    assert_eq!(u.Name, "alice2");
    assert_eq!(idp.srv.requests_to("/token").len(), 2);
    let auth: Vec<_> = idp.srv.requests_to("/admin/realms/myrealm/users/u1").iter().map(|r| r.header("authorization").unwrap().to_string()).collect();
    assert_eq!(auth, vec!["Bearer kc-token-1", "Bearer kc-token-1", "Bearer kc-token-2"]);

    // a login that keeps producing a rejected token surfaces the 401 instead of looping
    idp.state.lock().unwrap().kc_valid_token = "never".into();
    let e = o.LookupUser(&arn, "u1").await.unwrap_err();
    assert!(provider::IsErrAccessTokenExpired(&e), "{e}");
}

#[tokio::test]
async fn a_server_error_is_reported_with_its_status() {
    let _e = clean();
    let idp = Idp::start();
    let p = provider::KeyCloak(vec![
        provider::WithAdminURL(format!("{}/admin", idp.srv.base())),
        provider::WithRealm("boom".into()),
        provider::WithOpenIDConfig(provider::DiscoveryDoc { TokenEndpoint: format!("{}/token", idp.srv.base()), ..Default::default() }),
        provider::WithTransport(Some(client())),
    ])
    .unwrap();
    // before the login there is no token to present
    assert!(provider::IsErrAccessTokenExpired(&p.LookupUser("u1").await.unwrap_err()));
    p.LoginWithClientID("cid", "sec").await.unwrap();
    let e = p.LookupUser("u1").await.unwrap_err().to_string();
    assert!(e.contains("keycloak user lookup returned 500"), "{e}");
    assert!(provider::IsErrNotImplemented(&p.LoginWithUser("a", "b").await.unwrap_err()));
}

#[tokio::test]
async fn the_provider_needs_an_admin_url_a_token_endpoint_and_defaults_the_realm() {
    let _e = clean();
    let e = |opts: Vec<provider::Option_>| provider::KeyCloak(opts).err().unwrap().to_string();
    assert_eq!(e(vec![]), "Admin URL cannot be empty");
    assert!(e(vec![provider::WithAdminURL("::bad".into())]).contains("Unable to parse the adminURL"));
    assert_eq!(e(vec![provider::WithAdminURL("http://127.0.0.1:1".into())]), "missing OpenID token endpoint");

    let idp = Idp::start();
    let p = provider::KeyCloak(vec![
        provider::WithAdminURL(format!("{}/admin", idp.srv.base())),
        provider::WithOpenIDConfig(provider::DiscoveryDoc { TokenEndpoint: format!("{}/token", idp.srv.base()), ..Default::default() }),
        provider::WithTransport(Some(client())),
    ])
    .unwrap();
    p.LoginWithClientID("c", "s").await.unwrap();
    p.LookupUser("u1").await.unwrap();
    assert_eq!(idp.srv.requests_to("/admin/realms/master/users/u1").len(), 1, "realm defaults to master");
}

#[tokio::test]
async fn an_unsupported_vendor_fails_the_lookup_and_no_vendor_means_always_enabled_users() {
    let _e = clean();
    let idp = Idp::start();
    let line = format!("identity_openid config_url={} client_id=cid client_secret=s role_policy=rw vendor=acme", idp.config_url());
    let mut c = cfg(&[&line]);
    let e = openid::LookupConfig(&mut c, Some(client()), None, "").await.err().unwrap().to_string();
    assert!(e.contains("Unsupported vendor"), "{e}");

    let (idp, o, _arn) = setup("", "").await;
    assert!(!o.ProviderEnabled());
    let u = o.LookupUser("arn:not:one", "someone").await.unwrap();
    assert_eq!((u.ID.as_str(), u.Enabled), ("someone", true));
    assert!(idp.srv.requests_to("/token").is_empty());
}

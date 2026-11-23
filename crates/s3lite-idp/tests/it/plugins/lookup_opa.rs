use s3lite_idp::internal::config::identity::plugin as authn;
use s3lite_idp::internal::config::policy::plugin as authz;
use s3lite_time::Timestamp;
use crate::common::{cfg, clean, client, env_with};
use crate::http::{HttpServer, Resp};
use s3lite_config::internal::config;
use s3lite_idp::internal::config::identity::tls;
use s3lite_idp::internal::config::policy::opa;
use s3lite_kernel::domain::kernel::arn;
use s3lite_policy::domain::policy;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use crate::plugins::authn_lookup::{counter, pol_args};

#[tokio::test]
async fn authz_lookup_validates_and_the_decision_formats_are_understood() {
    let _e = clean();
    let server = HttpServer::start(|_, value| match value.path() {
        "/bool" => Resp::json(200, &json!({"result": true})),
        "/nested" => Resp::json(200, &json!({"result": {"allow": false}})),
        "/nested_without_allow" => Resp::json(200, &json!({"result": {"deny": true}})),
        "/null" => Resp::json(200, &json!({"result": null})),
        "/junk" => Resp::text(200, "this is not json"),
        "/text" => Resp::json(200, &json!({"result": "yes"})),
        "/err" => Resp::text(502, "bad gateway"),
        "/big" => Resp::text(200, &"x".repeat((1 << 20) + 10)),
        _ => Resp::empty(200),
    });
    let decide = |path: &str| {
        let url = format!("{}{path}", server.base());
        async move {
            let test_cfg = cfg(&[&format!("policy_plugin url={url} auth_token=tok")]);
            let args = authz::lookup_config(&test_cfg, None).await.unwrap();
            let test_authz = authz::new(authz::Args { transport: Some(client()), ..args }).expect("configured");
            test_authz.is_allowed(pol_args()).await
        }
    };
    assert!(decide("/bool").await.unwrap());
    assert!(!decide("/nested").await.unwrap());
    assert!(decide("/null").await.unwrap_err().to_string().contains("no boolean decision"));
    assert!(decide("/junk").await.is_err());
    assert!(decide("/nested_without_allow").await.unwrap_err().to_string().contains("no boolean decision"));
    assert!(decide("/text").await.unwrap_err().to_string().contains("no boolean decision"));
    assert_eq!(decide("/err").await.unwrap_err().to_string(), "authorization plugin returned HTTP 502");
    assert!(decide("/big").await.unwrap_err().to_string().contains("too large"));

    // the request: JSON body {"input": args} with the bearer-less token header
    let request = server.requests_to("/bool").into_iter().find(|value| !value.body.is_empty()).expect("decision request");
    assert_eq!(request.header("authorization"), Some("tok"));
    let body: serde_json::Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(body["input"]["account"], json!("alice"));
    assert_eq!(body["input"]["bucket"], json!("photos"));
    assert_eq!(body["input"]["owner"], json!(false));
}

#[tokio::test]
async fn authz_lookup_needs_no_http_settings_and_honours_enable_http2() {
    let _e = clean();
    let server = HttpServer::start(|_, _| Resp::empty(200));
    // without a URL nothing is configured
    let args = authz::lookup_config(&cfg(&[]), None).await.unwrap();
    assert!(args.url.is_none() && authz::new(args).is_none());
    let test_cfg = cfg(&[&format!("policy_plugin url={} enable_http2=on", server.base())]);
    let args = authz::lookup_config(&test_cfg, None).await.unwrap();
    assert!(args.transport.is_some());
    assert_eq!(server.requests().len(), 1, "validated once");
    let test_cfg = cfg(&[&format!("policy_plugin url={} enable_http2=maybe", server.base())]);
    assert!(authz::lookup_config(&test_cfg, None).await.is_err());
    assert!(authz::enabled(cfg(&[&format!("policy_plugin url={}", server.base())]).kv(config::POLICY_PLUGIN_SUB_SYS, "_")));
}

#[tokio::test]
async fn opa_lookup_validates_the_endpoint_with_its_token() {
    let _e = clean();
    let server = HttpServer::start(|_, _| Resp::empty(200));
    let (closed, hook) = counter();
    let kv = cfg(&[&format!("policy_opa url={}/allow auth_token=t1", server.base())]).kv(config::POLICY_OPA_SUB_SYS, "_").clone();
    let args = opa::lookup_config(&kv, Some(client()), Some(hook)).await.unwrap();
    assert_eq!(args.auth_token, "t1");
    assert_eq!(args.url.as_ref().unwrap().string(), format!("{}/allow", server.base()));
    let probe = &server.requests()[0];
    assert_eq!((probe.method.as_str(), probe.path()), ("POST", "/allow"));
    assert_eq!(probe.header("authorization"), Some("t1"));
    assert_eq!(probe.header("content-type"), Some("application/json"));
    assert_eq!(closed.load(Ordering::SeqCst), 1, "the response is handed to the close hook");

    // without a token no authorization header is sent
    let kv = cfg(&[&format!("policy_opa url={}/open", server.base())]).kv(config::POLICY_OPA_SUB_SYS, "_").clone();
    opa::lookup_config(&kv, Some(client()), None).await.unwrap();
    assert_eq!(server.requests_to("/open")[0].header("authorization"), None);

    // nothing configured: no endpoint
    let none = opa::lookup_config(cfg(&[]).kv(config::POLICY_OPA_SUB_SYS, "_"), None, None).await.unwrap();
    assert!(none.url.is_none());
    // an unreachable endpoint fails the validation request
    let kv = cfg(&["policy_opa url=http://127.0.0.1:1/never"]).kv(config::POLICY_OPA_SUB_SYS, "_").clone();
    assert!(opa::lookup_config(&kv, Some(client()), None).await.is_err());
    // only http(s) endpoints are accepted
    let kv = cfg(&["policy_opa url=ftp://127.0.0.1/x"]).kv(config::POLICY_OPA_SUB_SYS, "_").clone();
    assert!(opa::lookup_config(&kv, Some(client()), None).await.is_err());
    // keys other than the connector's are rejected
    let mut bad = cfg(&[]).kv(config::POLICY_OPA_SUB_SYS, "_").clone();
    bad.set("nonsense", "1");
    assert!(opa::lookup_config(&bad, None, None).await.err().unwrap().to_string().contains("nonsense"));
}

#[test]
fn opa_args_are_the_opa_part_of_the_v33_config_file() {
    let args: opa::Args = serde_json::from_str(r#"{"url":"http://opa:8181/v1/data/x","authToken":"tok"}"#).unwrap();
    assert_eq!((args.url.as_ref().unwrap().string().as_str(), args.auth_token.as_str()), ("http://opa:8181/v1/data/x", "tok"));
    let again: opa::Args = serde_json::from_str(&serde_json::to_string(&args.clone()).unwrap()).unwrap();
    assert_eq!((again.url.unwrap().string(), again.auth_token), ("http://opa:8181/v1/data/x".to_string(), "tok".to_string()));
    let empty = opa::Args::default();
    assert!(empty.url.is_none() && serde_json::to_string(&empty).unwrap().contains("authToken"));
}

#[tokio::test]
async fn opa_environment_variables_win_and_the_legacy_ones_win_over_those() {
    let server = HttpServer::start(|_, _| Resp::empty(200));
    let current = format!("{}/current", server.base());
    let old = format!("{}/legacy", server.base());
    let _e = env_with(&[("S3LITE_POLICY_OPA_URL", &current), ("S3LITE_POLICY_OPA_AUTH_TOKEN", "cur-tok")]);
    let kv = cfg(&["policy_opa url=http://127.0.0.1:1/stored"]).kv(config::POLICY_OPA_SUB_SYS, "_").clone();
    let test_config = opa::lookup_config(&kv, Some(client()), None).await.unwrap();
    assert_eq!((test_config.url.as_ref().unwrap().string(), test_config.auth_token.as_str()), (current.clone(), "cur-tok"));
    drop(_e);
    let _e = env_with(&[("S3LITE_POLICY_OPA_URL", &current), ("S3LITE_IAM_OPA_URL", &old), ("S3LITE_IAM_OPA_AUTHTOKEN", "old-tok")]);
    let test_config = opa::lookup_config(&kv, Some(client()), None).await.unwrap();
    assert_eq!((test_config.url.unwrap().string(), test_config.auth_token.as_str()), (old, "old-tok"));
}

#[test]
fn opa_legacy_settings_are_written_into_the_policy_opa_sub_system() {
    let _e = clean();
    let mut test_cfg = cfg(&[]);
    let args = opa::Args { url: Some(s3lite_kernel::domain::kernel::net::parse_httpurl("http://opa:8181/v1/data/x").unwrap()), auth_token: "t".into(), ..Default::default() };
    opa::set_policy_opa_config(&mut test_cfg, &args);
    let kv = test_cfg.kv(config::POLICY_OPA_SUB_SYS, "_");
    assert_eq!(kv.get_value("url"), "http://opa:8181/v1/data/x");
    assert_eq!(kv.get_value("auth_token"), "t");
    assert!(opa::enabled(kv));
    // nothing is written for settings without an endpoint
    let mut untouched = cfg(&[]);
    opa::set_policy_opa_config(&mut untouched, &opa::Args::default());
    opa::set_policy_opa_config(&mut untouched, &opa::Args { url: Some(s3lite_kernel::domain::kernel::net::URL::default()), ..Default::default() });
    assert!(!opa::enabled(untouched.kv(config::POLICY_OPA_SUB_SYS, "_")));
}

// --------------------------------------------------------------------------------------------------------------
// STS TLS identity
// --------------------------------------------------------------------------------------------------------------

#[test]
fn tls_identity_is_off_unless_the_enable_variable_is_set() {
    {
        let _e = clean();
        let found = tls::lookup(&tls::DEFAULT_KVS).unwrap();
        assert!(!found.enabled && !found.insecure_skip_verify);
    }
    {
        let _e = env_with(&[("S3LITE_IDENTITY_TLS_ENABLE", "on")]);
        let found = tls::lookup(&tls::DEFAULT_KVS).unwrap();
        assert!(found.enabled && !found.insecure_skip_verify);
    }
    {
        let _e = env_with(&[("S3LITE_IDENTITY_TLS_ENABLE", "on"), ("S3LITE_IDENTITY_TLS_SKIP_VERIFY", "on")]);
        assert!(tls::lookup(&tls::DEFAULT_KVS).unwrap().insecure_skip_verify);
    }
    {
        // the stored key applies when the variable is absent
        let _e = env_with(&[("S3LITE_IDENTITY_TLS_ENABLE", "on")]);
        let kv = cfg(&["identity_tls skip_verify=on"]).kv(config::IDENTITY_TLS_SUB_SYS, "_").clone();
        assert!(tls::lookup(&kv).unwrap().insecure_skip_verify);
    }
    {
        let _e = env_with(&[("S3LITE_IDENTITY_TLS_ENABLE", "perhaps")]);
        assert!(tls::lookup(&tls::DEFAULT_KVS).is_err());
    }
    {
        let _e = env_with(&[("S3LITE_IDENTITY_TLS_ENABLE", "on"), ("S3LITE_IDENTITY_TLS_SKIP_VERIFY", "perhaps")]);
        assert!(tls::lookup(&tls::DEFAULT_KVS).is_err());
    }
}

#[test]
fn tls_identity_expiry_is_bounded() {
    let config = tls::Config::default();
    assert_eq!(config.get_expiry_duration("").unwrap(), Duration::from_secs(3600));
    assert_eq!(config.get_expiry_duration("900").unwrap(), Duration::from_secs(900));
    assert_eq!(config.get_expiry_duration("31536000").unwrap(), Duration::from_secs(31_536_000));
    for bad in ["899", "31536001", "-1", "x"] {
        assert!(config.get_expiry_duration(bad).is_err(), "{bad}");
    }
}

#[test]
fn tls_identity_rejects_unknown_keys() {
    let _e = clean();
    let mut kv = tls::DEFAULT_KVS.clone();
    kv.set("unknown", "1");
    assert!(tls::lookup(&kv).err().unwrap().to_string().contains("unknown"));
}

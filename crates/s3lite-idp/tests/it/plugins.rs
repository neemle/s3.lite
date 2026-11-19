//! The AuthN plugin (`identity::plugin`), the AuthZ plugin and the OPA connector (`policy::{plugin,opa}`) against a
//! fake endpoint, plus the STS TLS identity settings.
use s3lite_time::Timestamp;
use crate::common::{cfg, clean, client, env_with};
use crate::http::{HttpServer, Resp};
use s3lite_config::internal::config;
use s3lite_idp::internal::config::identity::{plugin as authn, tls};
use s3lite_idp::internal::config::policy::{opa, plugin as authz};
use s3lite_kernel::domain::kernel::{arn};
use s3lite_policy::domain::policy;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

type CloseFn = Arc<dyn Fn(reqwest::Response) + Send + Sync>;

fn counter() -> (Arc<AtomicUsize>, CloseFn) {
    let n = Arc::new(AtomicUsize::new(0));
    let n2 = n.clone();
    (n, Arc::new(move |_r| {
        n2.fetch_add(1, Ordering::SeqCst);
    }))
}

fn authn_kv(url: &str, extra: &str) -> config::KVS {
    let mut kv = authn::DEFAULT_KVS.clone();
    kv.set("url", url);
    for pair in extra.split_whitespace() {
        let (k, value) = pair.split_once('=').unwrap();
        kv.set(k, value.trim_matches('"'));
    }
    kv
}

fn sha1_id(url: &str) -> String {
    use sha1::Digest;
    crate::idp::b64(&sha1::Sha1::digest(url.as_bytes()))
}

// --------------------------------------------------------------------------------------------------------------
// AuthN plugin
// --------------------------------------------------------------------------------------------------------------

#[tokio::test]
async fn authn_lookup_validates_the_endpoint_and_derives_a_stable_role_arn() {
    let _e = clean();
    let server = HttpServer::start(|_, _| Resp::empty(200));
    let url = format!("{}/auth", server.base());
    let (closed, hook) = counter();
    let kv = authn_kv(&url, "role_policy=readwrite auth_token=tok");
    let (args, value) = authn::lookup_config(&kv, Some(client()), Some(hook), "us-east-1").await;
    value.unwrap();
    assert_eq!(args.role_policy, "readwrite");
    assert_eq!(args.role_arn, arn::new_iam_role_arn(&format!("idmp-{}", sha1_id(&url)), "us-east-1").unwrap());
    let probe = &server.requests()[0];
    assert_eq!((probe.method.as_str(), probe.path()), ("POST", "/auth"));
    assert_eq!(probe.header("authorization"), Some("tok"));
    assert_eq!(probe.header("content-type"), Some("application/json"));
    assert_eq!(closed.load(Ordering::SeqCst), 1, "the response is handed to the close hook");

    // an explicit role id wins over the URL hash
    let (args, value) = authn::lookup_config(&authn_kv(&url, "role_policy=rw role_id=my_role-1"), Some(client()), None, "").await;
    value.unwrap();
    assert_eq!(args.role_arn, arn::new_iam_role_arn("idmp-my_role-1", "").unwrap());
}

#[tokio::test]
async fn authn_lookup_rejects_bad_settings() {
    let _e = clean();
    let server = HttpServer::start(|_, _| Resp::empty(200));
    let url = server.base();
    let (_, value) = authn::lookup_config(&authn_kv(&url, ""), Some(client()), None, "").await;
    assert_eq!(value.unwrap_err().to_string(), "A role policy must be specified for Identity Management Plugin");
    let (_, value) = authn::lookup_config(&authn_kv(&url, "role_policy=rw role_id=bad!id"), Some(client()), None, "").await;
    assert!(value.unwrap_err().to_string().contains("Role ID must match"));
    // nothing configured is fine and yields empty args
    let (args, value) = authn::lookup_config(&cfg(&[]).kv(config::IDENTITY_PLUGIN_SUB_SYS, "_").clone(), None, None, "").await;
    value.unwrap();
    assert!(args.url.is_none());
    // an unreachable endpoint fails the validation request
    let dead = {
        let idp = HttpServer::start(|_, _| Resp::empty(200));
        idp.base()
    };
    let (_, value) = authn::lookup_config(&authn_kv(&dead, "role_policy=rw"), Some(client()), None, "").await;
    assert!(value.is_err());
    // only http(s) endpoints are accepted
    let (_, value) = authn::lookup_config(&authn_kv("ftp://127.0.0.1/hook", "role_policy=rw"), Some(client()), None, "").await;
    assert!(value.is_err());
    // keys other than the plugin's are rejected
    let mut bad = authn_kv(&url, "role_policy=rw");
    bad.set("nonsense", "1");
    let (_, value) = authn::lookup_config(&bad, Some(client()), None, "").await;
    assert!(value.unwrap_err().to_string().contains("nonsense"));
}

#[tokio::test]
async fn authn_lookup_reads_the_environment_first() {
    let server = HttpServer::start(|_, _| Resp::empty(200));
    let url = format!("{}/env", server.base());
    let _e = env_with(&[("S3LITE_IDENTITY_PLUGIN_URL", &url), ("S3LITE_IDENTITY_PLUGIN_ROLE_POLICY", "envpol"), ("S3LITE_IDENTITY_PLUGIN_AUTH_TOKEN", "envtok")]);
    let kv = authn_kv("http://127.0.0.1:1/stored", "role_policy=stored");
    let (args, value) = authn::lookup_config(&kv, Some(client()), None, "").await;
    value.unwrap();
    assert_eq!((args.role_policy.as_str(), args.auth_token.as_str()), ("envpol", "envtok"));
    assert_eq!(args.url.unwrap().string(), url);
}

struct Authn {
    srv: HttpServer,
    plugin: Arc<authn::AuthNPlugin>,
    arn: arn::ARN,
    stop: CancellationToken,
}

async fn authn_plugin(handler: impl Fn(&crate::http::Req) -> Resp + Send + Sync + 'static, token: &str) -> Authn {
    let server = HttpServer::start(move |_, item| handler(item));
    let url = format!("{}/authn?keep=1", server.base());
    let kv = authn_kv(&url, &format!("role_policy=rw auth_token={token}"));
    let (args, item) = authn::lookup_config(&kv, Some(client()), None, "us-east-1").await;
    item.unwrap();
    let arn = args.role_arn.clone();
    let stop = CancellationToken::new();
    let plugin = authn::new(stop.clone(), args).expect("configured");
    Authn { srv: server, plugin, arn, stop }
}

#[tokio::test]
async fn authn_authenticate_sends_the_token_and_parses_success_and_failure() {
    let _e = clean();
    let resp = authn_plugin(
        |value| match value.query("token").as_deref() {
            Some("good") => Resp::json(200, &json!({"user": "alice", "maxValiditySeconds": 3600, "claims": {"dept": "eng"}})),
            Some("denied") => Resp::json(403, &json!({"reason": "no entry"})),
            Some("short") => Resp::json(200, &json!({"user": "a", "maxValiditySeconds": 899, "claims": {}})),
            Some("long") => Resp::json(200, &json!({"user": "a", "maxValiditySeconds": 31_536_001, "claims": {}})),
            Some("boom") => Resp::text(500, "oops"),
            _ => Resp::empty(200),
        },
        "plugin-token",
    )
    .await;
    let ok = resp.plugin.authenticate(resp.arn.clone(), "good").await.unwrap();
    let success = ok.success.expect("success");
    assert_eq!((success.user.as_str(), success.max_validity_seconds), ("alice", 3600));
    assert_eq!(success.claims["dept"], json!("eng"));
    assert!(ok.failure.is_none());
    let sent = resp.srv.requests().into_iter().find(|value| value.query("token").as_deref() == Some("good")).unwrap();
    assert_eq!(sent.method, "POST");
    assert_eq!(sent.query("keep").as_deref(), Some("1"), "existing query parameters survive");
    assert_eq!(sent.header("authorization"), Some("plugin-token"));

    let denied = resp.plugin.authenticate(resp.arn.clone(), "denied").await.unwrap();
    assert_eq!(denied.failure.unwrap().reason, "no entry");
    assert!(denied.success.is_none());

    for item in ["short", "long"] {
        let error = resp.plugin.authenticate(resp.arn.clone(), item).await.err().unwrap().to_string();
        assert!(error.contains("invalid validity duration"), "{item}: {error}");
    }
    let error = resp.plugin.authenticate(resp.arn.clone(), "boom").await.err().unwrap().to_string();
    assert_eq!(error, "Invalid status code 500 from auth plugin");
    // a 200 without a JSON body is a decode error
    assert!(resp.plugin.authenticate(resp.arn.clone(), "empty").await.is_err());
    resp.stop.cancel();
}

#[tokio::test]
async fn authn_authenticate_checks_the_role_arn_and_reports_the_role_policy() {
    let _e = clean();
    let resp = authn_plugin(|_| Resp::empty(200), "").await;
    let other = arn::new_iam_role_arn("other", "us-east-1").unwrap();
    let error = resp.plugin.authenticate(other.clone(), "t").await.err().unwrap().to_string();
    assert_eq!(error, format!("Invalid role ARN value: {}", other.string()));
    assert!(resp.srv.requests().len() == 1, "only the validation request reached the endpoint");
    let info = resp.plugin.get_role_info();
    assert_eq!(info.len(), 1);
    assert_eq!(info[&resp.arn], "rw");
    resp.stop.cancel();
}

#[tokio::test]
async fn authn_request_statistics_cover_the_last_whole_minute() {
    let _e = clean();
    let resp = authn_plugin(|_| Resp::empty(200), "").await;
    let now = Timestamp::now();
    let ago = |number: i64| Timestamp(now.0 - chrono::Duration::seconds(number));
    let service_metrics = &resp.plugin.service_metrics;
    service_metrics.accum_request_rtt(ago(130), 10.0, true);
    service_metrics.accum_request_rtt(ago(130), 30.0, true);
    service_metrics.accum_request_rtt(ago(130), 0.0, false);
    service_metrics.accum_request_rtt(ago(130), 20.0, true);
    // nothing is "last full minute" yet
    assert_eq!(resp.plugin.metrics().total_requests, 0);
    // a request in a later minute rolls the earlier minute into the report
    service_metrics.accum_request_rtt(now.clone(), 5.0, true);
    let metrics = resp.plugin.metrics();
    assert_eq!((metrics.total_requests, metrics.failed_requests), (4, 1));
    assert!((metrics.avg_succ_rtt_ms - 20.0).abs() < 1e-9 && (metrics.max_succ_rtt_ms - 30.0).abs() < 1e-9, "{} {}", metrics.avg_succ_rtt_ms, metrics.max_succ_rtt_ms);
    // a late request of the reported minute still counts
    service_metrics.accum_request_rtt(ago(130), 0.0, false);
    assert_eq!((resp.plugin.metrics().total_requests, resp.plugin.metrics().failed_requests), (5, 2));
    // a request older than the two tracked minutes is ignored
    service_metrics.accum_request_rtt(ago(3600), 99.0, true);
    assert_eq!(resp.plugin.metrics().total_requests, 5);
    // connectivity timestamps: the last success is the latest successful request
    assert!(metrics.last_reachable_secs < 5.0, "{}", metrics.last_reachable_secs);
    resp.stop.cancel();
}

#[tokio::test]
async fn authn_connectivity_check_and_shutdown() {
    let _e = clean();
    let resp = authn_plugin(|item| if item.method == "HEAD" { Resp::empty(200) } else { Resp::empty(200) }, "t").await;
    let ctx = CancellationToken::new();
    assert!(resp.plugin.check_connectivity(&ctx).await);
    assert!(resp.srv.requests().iter().any(|item| item.method == "HEAD" && item.header("authorization") == Some("t")));
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(!resp.plugin.check_connectivity(&cancelled).await);

    // the periodic health check ends when the plugin is shut down
    let part = resp.plugin.clone();
    let task = tokio::spawn(async move { part.do_periodic_health_check().await });
    resp.stop.cancel();
    tokio::time::timeout(Duration::from_secs(5), task).await.expect("health check stops on shutdown").unwrap();

    let dead = authn_plugin(|_| Resp::empty(200), "").await;
    let url = dead.srv.base();
    drop(dead.srv);
    let mut args = authn::Args::default();
    args.url = Some(s3lite_kernel::domain::kernel::net::parse_httpurl(&url).unwrap());
    let part = authn::new(CancellationToken::new(), args).unwrap();
    assert!(!part.check_connectivity(&CancellationToken::new()).await, "an unreachable endpoint is reported");
}

#[test]
fn authn_is_off_without_an_endpoint() {
    let _e = clean();
    assert!(!authn::enabled(&authn::DEFAULT_KVS));
    assert!(authn::enabled(&authn_kv("http://x", "")));
}

// --------------------------------------------------------------------------------------------------------------
// AuthZ plugin and OPA
// --------------------------------------------------------------------------------------------------------------

fn pol_args() -> policy::Args {
    policy::Args { account_name: "alice".into(), bucket_name: "photos".into(), is_owner: false, ..Default::default() }
}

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

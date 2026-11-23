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
use crate::plugins::close_fn::CloseFn;
use crate::plugins::authn::Authn;

pub(super) fn counter() -> (Arc<AtomicUsize>, CloseFn) {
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

pub(super) fn pol_args() -> policy::Args {
    policy::Args { account_name: "alice".into(), bucket_name: "photos".into(), is_owner: false, ..Default::default() }
}

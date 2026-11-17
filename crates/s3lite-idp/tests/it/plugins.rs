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
    let mut kv = authn::DefaultKVS.clone();
    kv.Set("url", url);
    for pair in extra.split_whitespace() {
        let (k, v) = pair.split_once('=').unwrap();
        kv.Set(k, v.trim_matches('"'));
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
    let srv = HttpServer::start(|_, _| Resp::empty(200));
    let url = format!("{}/auth", srv.base());
    let (closed, hook) = counter();
    let kv = authn_kv(&url, "role_policy=readwrite auth_token=tok");
    let (args, r) = authn::LookupConfig(&kv, Some(client()), Some(hook), "us-east-1").await;
    r.unwrap();
    assert_eq!(args.RolePolicy, "readwrite");
    assert_eq!(args.RoleARN, arn::NewIAMRoleARN(&format!("idmp-{}", sha1_id(&url)), "us-east-1").unwrap());
    let probe = &srv.requests()[0];
    assert_eq!((probe.method.as_str(), probe.path()), ("POST", "/auth"));
    assert_eq!(probe.header("authorization"), Some("tok"));
    assert_eq!(probe.header("content-type"), Some("application/json"));
    assert_eq!(closed.load(Ordering::SeqCst), 1, "the response is handed to the close hook");

    // an explicit role id wins over the URL hash
    let (args, r) = authn::LookupConfig(&authn_kv(&url, "role_policy=rw role_id=my_role-1"), Some(client()), None, "").await;
    r.unwrap();
    assert_eq!(args.RoleARN, arn::NewIAMRoleARN("idmp-my_role-1", "").unwrap());
}

#[tokio::test]
async fn authn_lookup_rejects_bad_settings() {
    let _e = clean();
    let srv = HttpServer::start(|_, _| Resp::empty(200));
    let url = srv.base();
    let (_, r) = authn::LookupConfig(&authn_kv(&url, ""), Some(client()), None, "").await;
    assert_eq!(r.unwrap_err().to_string(), "A role policy must be specified for Identity Management Plugin");
    let (_, r) = authn::LookupConfig(&authn_kv(&url, "role_policy=rw role_id=bad!id"), Some(client()), None, "").await;
    assert!(r.unwrap_err().to_string().contains("Role ID must match"));
    // nothing configured is fine and yields empty args
    let (args, r) = authn::LookupConfig(&cfg(&[]).kv(config::IdentityPluginSubSys, "_").clone(), None, None, "").await;
    r.unwrap();
    assert!(args.URL.is_none());
    // an unreachable endpoint fails the validation request
    let dead = {
        let s = HttpServer::start(|_, _| Resp::empty(200));
        s.base()
    };
    let (_, r) = authn::LookupConfig(&authn_kv(&dead, "role_policy=rw"), Some(client()), None, "").await;
    assert!(r.is_err());
    // keys other than the plugin's are rejected
    let mut bad = authn_kv(&url, "role_policy=rw");
    bad.Set("nonsense", "1");
    let (_, r) = authn::LookupConfig(&bad, Some(client()), None, "").await;
    assert!(r.unwrap_err().to_string().contains("nonsense"));
}

#[tokio::test]
async fn authn_lookup_reads_the_environment_first() {
    let srv = HttpServer::start(|_, _| Resp::empty(200));
    let url = format!("{}/env", srv.base());
    let _e = env_with(&[("S3LITE_IDENTITY_PLUGIN_URL", &url), ("S3LITE_IDENTITY_PLUGIN_ROLE_POLICY", "envpol"), ("S3LITE_IDENTITY_PLUGIN_AUTH_TOKEN", "envtok")]);
    let kv = authn_kv("http://127.0.0.1:1/stored", "role_policy=stored");
    let (args, r) = authn::LookupConfig(&kv, Some(client()), None, "").await;
    r.unwrap();
    assert_eq!((args.RolePolicy.as_str(), args.AuthToken.as_str()), ("envpol", "envtok"));
    assert_eq!(args.URL.unwrap().String(), url);
}

struct Authn {
    srv: HttpServer,
    plugin: Arc<authn::AuthNPlugin>,
    arn: arn::ARN,
    stop: CancellationToken,
}

async fn authn_plugin(handler: impl Fn(&crate::http::Req) -> Resp + Send + Sync + 'static, token: &str) -> Authn {
    let srv = HttpServer::start(move |_, r| handler(r));
    let url = format!("{}/authn?keep=1", srv.base());
    let kv = authn_kv(&url, &format!("role_policy=rw auth_token={token}"));
    let (args, r) = authn::LookupConfig(&kv, Some(client()), None, "us-east-1").await;
    r.unwrap();
    let arn = args.RoleARN.clone();
    let stop = CancellationToken::new();
    let plugin = authn::New(stop.clone(), args).expect("configured");
    Authn { srv, plugin, arn, stop }
}

#[tokio::test]
async fn authn_authenticate_sends_the_token_and_parses_success_and_failure() {
    let _e = clean();
    let a = authn_plugin(
        |r| match r.query("token").as_deref() {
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
    let ok = a.plugin.Authenticate(a.arn.clone(), "good").await.unwrap();
    let s = ok.Success.expect("success");
    assert_eq!((s.User.as_str(), s.MaxValiditySeconds), ("alice", 3600));
    assert_eq!(s.Claims["dept"], json!("eng"));
    assert!(ok.Failure.is_none());
    let sent = a.srv.requests().into_iter().find(|r| r.query("token").as_deref() == Some("good")).unwrap();
    assert_eq!(sent.method, "POST");
    assert_eq!(sent.query("keep").as_deref(), Some("1"), "existing query parameters survive");
    assert_eq!(sent.header("authorization"), Some("plugin-token"));

    let denied = a.plugin.Authenticate(a.arn.clone(), "denied").await.unwrap();
    assert_eq!(denied.Failure.unwrap().Reason, "no entry");
    assert!(denied.Success.is_none());

    for t in ["short", "long"] {
        let e = a.plugin.Authenticate(a.arn.clone(), t).await.err().unwrap().to_string();
        assert!(e.contains("invalid validity duration"), "{t}: {e}");
    }
    let e = a.plugin.Authenticate(a.arn.clone(), "boom").await.err().unwrap().to_string();
    assert_eq!(e, "Invalid status code 500 from auth plugin");
    // a 200 without a JSON body is a decode error
    assert!(a.plugin.Authenticate(a.arn.clone(), "empty").await.is_err());
    a.stop.cancel();
}

#[tokio::test]
async fn authn_authenticate_checks_the_role_arn_and_reports_the_role_policy() {
    let _e = clean();
    let a = authn_plugin(|_| Resp::empty(200), "").await;
    let other = arn::NewIAMRoleARN("other", "us-east-1").unwrap();
    let e = a.plugin.Authenticate(other.clone(), "t").await.err().unwrap().to_string();
    assert_eq!(e, format!("Invalid role ARN value: {}", other.String()));
    assert!(a.srv.requests().len() == 1, "only the validation request reached the endpoint");
    let info = a.plugin.GetRoleInfo();
    assert_eq!(info.len(), 1);
    assert_eq!(info[&a.arn], "rw");
    a.stop.cancel();
}

#[tokio::test]
async fn authn_request_statistics_cover_the_last_whole_minute() {
    let _e = clean();
    let a = authn_plugin(|_| Resp::empty(200), "").await;
    let now = Timestamp::now();
    let ago = |s: i64| Timestamp(now.0 - chrono::Duration::seconds(s));
    let m = &a.plugin.serviceMetrics;
    m.accumRequestRTT(ago(130), 10.0, true);
    m.accumRequestRTT(ago(130), 30.0, true);
    m.accumRequestRTT(ago(130), 0.0, false);
    // nothing is "last full minute" yet
    assert_eq!(a.plugin.Metrics().TotalRequests, 0);
    // a request in a later minute rolls the earlier minute into the report
    m.accumRequestRTT(now.clone(), 5.0, true);
    let r = a.plugin.Metrics();
    assert_eq!((r.TotalRequests, r.FailedRequests), (3, 1));
    assert!((r.AvgSuccRTTMs - 20.0).abs() < 1e-9 && (r.MaxSuccRTTMs - 30.0).abs() < 1e-9, "{} {}", r.AvgSuccRTTMs, r.MaxSuccRTTMs);
    // a request older than the two tracked minutes is ignored
    m.accumRequestRTT(ago(3600), 99.0, true);
    assert_eq!(a.plugin.Metrics().TotalRequests, 3);
    // connectivity timestamps: the last success is the latest successful request
    assert!(r.LastReachableSecs < 5.0, "{}", r.LastReachableSecs);
    a.stop.cancel();
}

#[tokio::test]
async fn authn_connectivity_check_and_shutdown() {
    let _e = clean();
    let a = authn_plugin(|r| if r.method == "HEAD" { Resp::empty(200) } else { Resp::empty(200) }, "t").await;
    let ctx = CancellationToken::new();
    assert!(a.plugin.checkConnectivity(&ctx).await);
    assert!(a.srv.requests().iter().any(|r| r.method == "HEAD" && r.header("authorization") == Some("t")));
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(!a.plugin.checkConnectivity(&cancelled).await);

    // the periodic health check ends when the plugin is shut down
    let p = a.plugin.clone();
    let task = tokio::spawn(async move { p.doPeriodicHealthCheck().await });
    a.stop.cancel();
    tokio::time::timeout(Duration::from_secs(5), task).await.expect("health check stops on shutdown").unwrap();

    let dead = authn_plugin(|_| Resp::empty(200), "").await;
    let url = dead.srv.base();
    drop(dead.srv);
    let mut args = authn::Args::default();
    args.URL = Some(s3lite_kernel::domain::kernel::net::ParseHTTPURL(&url).unwrap());
    let p = authn::New(CancellationToken::new(), args).unwrap();
    assert!(!p.checkConnectivity(&CancellationToken::new()).await, "an unreachable endpoint is reported");
}

#[test]
fn authn_is_off_without_an_endpoint() {
    let _e = clean();
    assert!(!authn::Enabled(&authn::DefaultKVS));
    assert!(authn::Enabled(&authn_kv("http://x", "")));
}

// --------------------------------------------------------------------------------------------------------------
// AuthZ plugin and OPA
// --------------------------------------------------------------------------------------------------------------

fn pol_args() -> policy::Args {
    policy::Args { AccountName: "alice".into(), BucketName: "photos".into(), IsOwner: false, ..Default::default() }
}

#[tokio::test]
async fn authz_lookup_validates_and_the_decision_formats_are_understood() {
    let _e = clean();
    let srv = HttpServer::start(|_, r| match r.path() {
        "/bool" => Resp::json(200, &json!({"result": true})),
        "/nested" => Resp::json(200, &json!({"result": {"allow": false}})),
        "/null" => Resp::json(200, &json!({"result": null})),
        "/text" => Resp::json(200, &json!({"result": "yes"})),
        "/err" => Resp::text(502, "bad gateway"),
        "/big" => Resp::text(200, &"x".repeat((1 << 20) + 10)),
        _ => Resp::empty(200),
    });
    let decide = |path: &str| {
        let url = format!("{}{path}", srv.base());
        async move {
            let s = cfg(&[&format!("policy_plugin url={url} auth_token=tok")]);
            let args = authz::LookupConfig(&s, None).await.unwrap();
            let p = authz::New(authz::Args { Transport: Some(client()), ..args }).expect("configured");
            p.IsAllowed(pol_args()).await
        }
    };
    assert!(decide("/bool").await.unwrap());
    assert!(!decide("/nested").await.unwrap());
    assert!(decide("/null").await.unwrap_err().to_string().contains("no boolean decision"));
    assert!(decide("/text").await.unwrap_err().to_string().contains("no boolean decision"));
    assert_eq!(decide("/err").await.unwrap_err().to_string(), "authorization plugin returned HTTP 502");
    assert!(decide("/big").await.unwrap_err().to_string().contains("too large"));

    // the request: JSON body {"input": args} with the bearer-less token header
    let req = srv.requests_to("/bool").into_iter().find(|r| !r.body.is_empty()).expect("decision request");
    assert_eq!(req.header("authorization"), Some("tok"));
    let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
    assert_eq!(body["input"]["account"], json!("alice"));
    assert_eq!(body["input"]["bucket"], json!("photos"));
    assert_eq!(body["input"]["owner"], json!(false));
}

#[tokio::test]
async fn authz_lookup_needs_no_http_settings_and_honours_enable_http2() {
    let _e = clean();
    let srv = HttpServer::start(|_, _| Resp::empty(200));
    // without a URL nothing is configured
    let args = authz::LookupConfig(&cfg(&[]), None).await.unwrap();
    assert!(args.URL.is_none() && authz::New(args).is_none());
    let s = cfg(&[&format!("policy_plugin url={} enable_http2=on", srv.base())]);
    let args = authz::LookupConfig(&s, None).await.unwrap();
    assert!(args.Transport.is_some());
    assert_eq!(srv.requests().len(), 1, "validated once");
    let s = cfg(&[&format!("policy_plugin url={} enable_http2=maybe", srv.base())]);
    assert!(authz::LookupConfig(&s, None).await.is_err());
    assert!(authz::Enabled(&cfg(&[&format!("policy_plugin url={}", srv.base())]).kv(config::PolicyPluginSubSys, "_")));
}

#[tokio::test]
async fn opa_lookup_reads_the_legacy_and_current_variables_and_decides() {
    let srv = HttpServer::start(|_, r| match r.path() {
        "/allow" => Resp::json(200, &json!({"result": true})),
        "/authz" => Resp::json(200, &json!({"result": {"allow": true}})),
        "/deny" => Resp::json(200, &json!({"result": false})),
        "/junk" => Resp::text(200, "not json"),
        _ => Resp::empty(200),
    });
    let _e = clean();
    let (closed, hook) = counter();
    let go = |path: &str, extra: &str| {
        let kv = cfg(&[&format!("policy_opa url={}{path} {extra}", srv.base())]).kv(config::PolicyOPASubSys, "_").clone();
        async move {
            let args = opa::LookupConfig(&kv, Some(client()), None).await.unwrap();
            opa::New(args).unwrap()
        }
    };
    assert!(go("/allow", "auth_token=t1").await.IsAllowed(pol_args()).await.unwrap());
    assert!(go("/authz", "").await.IsAllowed(pol_args()).await.unwrap());
    assert!(!go("/deny", "").await.IsAllowed(pol_args()).await.unwrap());
    assert!(go("/junk", "").await.IsAllowed(pol_args()).await.is_err());
    let req = srv.requests_to("/allow").pop().unwrap();
    assert_eq!(req.header("authorization"), Some("t1"));
    let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
    assert_eq!(body["input"]["account"], json!("alice"));
    let _ = (closed, hook);
    // nothing configured: no connector
    let none = opa::LookupConfig(cfg(&[]).kv(config::PolicyOPASubSys, "_"), None, None).await.unwrap();
    assert!(none.URL.is_none() && opa::New(none).is_none());
}

#[tokio::test]
async fn opa_environment_variables_win_and_the_legacy_ones_win_over_those() {
    let srv = HttpServer::start(|_, _| Resp::empty(200));
    let cur = format!("{}/current", srv.base());
    let old = format!("{}/legacy", srv.base());
    let _e = env_with(&[("S3LITE_POLICY_OPA_URL", &cur), ("S3LITE_POLICY_OPA_AUTH_TOKEN", "cur-tok")]);
    let kv = cfg(&["policy_opa url=http://127.0.0.1:1/stored"]).kv(config::PolicyOPASubSys, "_").clone();
    let a = opa::LookupConfig(&kv, Some(client()), None).await.unwrap();
    assert_eq!((a.URL.as_ref().unwrap().String(), a.AuthToken.as_str()), (cur.clone(), "cur-tok"));
    drop(_e);
    let _e = env_with(&[("S3LITE_POLICY_OPA_URL", &cur), ("S3LITE_IAM_OPA_URL", &old), ("S3LITE_IAM_OPA_AUTHTOKEN", "old-tok")]);
    let a = opa::LookupConfig(&kv, Some(client()), None).await.unwrap();
    assert_eq!((a.URL.unwrap().String(), a.AuthToken.as_str()), (old, "old-tok"));
}

#[test]
fn opa_legacy_settings_are_written_into_the_policy_opa_sub_system() {
    let _e = clean();
    let mut s = cfg(&[]);
    let args = opa::Args { URL: Some(s3lite_kernel::domain::kernel::net::ParseHTTPURL("http://opa:8181/v1/data/x").unwrap()), AuthToken: "t".into(), ..Default::default() };
    opa::SetPolicyOPAConfig(&mut s, &args);
    let kv = s.kv(config::PolicyOPASubSys, "_");
    assert_eq!(kv.Get("url"), "http://opa:8181/v1/data/x");
    assert_eq!(kv.Get("auth_token"), "t");
    assert!(opa::Enabled(&kv));
}

// --------------------------------------------------------------------------------------------------------------
// STS TLS identity
// --------------------------------------------------------------------------------------------------------------

#[test]
fn tls_identity_is_off_unless_the_enable_variable_is_set() {
    {
        let _e = clean();
        let c = tls::Lookup(&tls::DefaultKVS).unwrap();
        assert!(!c.Enabled && !c.InsecureSkipVerify);
    }
    {
        let _e = env_with(&[("S3LITE_IDENTITY_TLS_ENABLE", "on")]);
        let c = tls::Lookup(&tls::DefaultKVS).unwrap();
        assert!(c.Enabled && !c.InsecureSkipVerify);
    }
    {
        let _e = env_with(&[("S3LITE_IDENTITY_TLS_ENABLE", "on"), ("S3LITE_IDENTITY_TLS_SKIP_VERIFY", "on")]);
        assert!(tls::Lookup(&tls::DefaultKVS).unwrap().InsecureSkipVerify);
    }
    {
        // the stored key applies when the variable is absent
        let _e = env_with(&[("S3LITE_IDENTITY_TLS_ENABLE", "on")]);
        let kv = cfg(&["identity_tls skip_verify=on"]).kv(config::IdentityTLSSubSys, "_").clone();
        assert!(tls::Lookup(&kv).unwrap().InsecureSkipVerify);
    }
    {
        let _e = env_with(&[("S3LITE_IDENTITY_TLS_ENABLE", "perhaps")]);
        assert!(tls::Lookup(&tls::DefaultKVS).is_err());
    }
}

#[test]
fn tls_identity_expiry_is_bounded() {
    let c = tls::Config::default();
    assert_eq!(c.GetExpiryDuration("").unwrap(), Duration::from_secs(3600));
    assert_eq!(c.GetExpiryDuration("900").unwrap(), Duration::from_secs(900));
    assert_eq!(c.GetExpiryDuration("31536000").unwrap(), Duration::from_secs(31_536_000));
    for bad in ["899", "31536001", "-1", "x"] {
        assert!(c.GetExpiryDuration(bad).is_err(), "{bad}");
    }
}

#[test]
fn tls_identity_rejects_unknown_keys() {
    let _e = clean();
    let mut kv = tls::DefaultKVS.clone();
    kv.Set("unknown", "1");
    assert!(tls::Lookup(&kv).err().unwrap().to_string().contains("unknown"));
}

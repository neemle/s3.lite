//! The failure and timing behaviour of the AuthN and AuthZ plugins: the periodic health check (on a paused clock),
//! the decision timeout, cut-off responses and arguments that no endpoint can serve.
use crate::it_tests::async_http::{AsyncServer, Behaviour};
use crate::it_tests::common::{cfg, clean, client};
use crate::it_tests::http::{truncated_body_base, HttpServer, Resp};
use s3lite_config::internal::config;
use crate::internal::config::identity::plugin as authn;
use crate::internal::config::policy::plugin as authz;
use s3lite_kernel::domain::kernel::net::{parse_httpurl, URL};
use s3lite_kernel::domain::kernel::arn;
use s3lite_policy::domain::policy;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

fn authn_args(base: &str) -> authn::Args {
    authn::Args {
        url: Some(parse_httpurl(&format!("{base}/hook")).unwrap()),
        transport: Some(client()),
        role_policy: "rw".into(),
        role_arn: arn::new_iam_role_arn("idmp-test", "").unwrap(),
        ..Default::default()
    }
}

fn counting_hook() -> (Arc<AtomicUsize>, Arc<dyn Fn(reqwest::Response) + Send + Sync>) {
    let counter = Arc::new(AtomicUsize::new(0));
    let counted = counter.clone();
    (
        counter,
        Arc::new(move |_response| {
            counted.fetch_add(1, Ordering::SeqCst);
        }),
    )
}

async fn closed_port_base() -> String {
    let server = AsyncServer::start(Behaviour::Ok).await;
    let base = server.base();
    server.stop().await;
    base
}

async fn until(mut done: impl FnMut() -> bool) {
    for _ in 0..1000 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the condition never became true");
}

#[tokio::test(start_paused = true)]
async fn the_periodic_health_check_records_when_the_plugin_endpoint_was_reachable_and_when_not() {
    let _e = clean();
    let server = AsyncServer::start(Behaviour::Ok).await;
    let plugin = authn::new(CancellationToken::new(), authn_args(&server.base())).expect("configured");
    // nothing has been checked yet: the last contact is the epoch
    assert!(plugin.metrics().last_reachable_secs > 1e9 && plugin.metrics().last_unreachable_secs > 1e9);

    // a minute later the endpoint answers the HEAD request of the health check
    tokio::time::sleep(Duration::from_secs(61)).await;
    until(|| plugin.metrics().last_reachable_secs < 60.0).await;
    assert_eq!(server.requests(), 1);
    assert!(plugin.metrics().last_unreachable_secs > 1e9);

    // the endpoint goes away: the next check reports it unreachable
    server.stop().await;
    tokio::time::sleep(Duration::from_secs(60)).await;
    until(|| plugin.metrics().last_unreachable_secs < 60.0).await;
}

#[tokio::test(start_paused = true)]
async fn a_decision_that_takes_more_than_a_minute_fails_with_a_deadline_error() {
    let _e = clean();
    let server = AsyncServer::start(Behaviour::Silent).await;
    let plugin = authz::new(authz::Args { url: Some(parse_httpurl(&server.base()).unwrap()), transport: Some(client()), ..Default::default() }).expect("configured");
    let started = tokio::time::Instant::now();
    let error = plugin.is_allowed(policy::Args::default()).await.unwrap_err();
    assert_eq!(error.to_string(), "context deadline exceeded");
    assert_eq!(started.elapsed(), Duration::from_secs(60));
}

#[tokio::test]
async fn a_decision_response_cut_off_in_the_body_is_an_error() {
    let _e = clean();
    let plugin = authz::new(authz::Args { url: Some(parse_httpurl(&truncated_body_base()).unwrap()), transport: Some(client()), ..Default::default() }).expect("configured");
    assert!(plugin.is_allowed(policy::Args::default()).await.is_err());
}

#[tokio::test]
async fn an_unreachable_decision_endpoint_is_an_error() {
    let _e = clean();
    let plugin = authz::new(authz::Args { url: Some(parse_httpurl(&closed_port_base().await).unwrap()), transport: Some(client()), ..Default::default() }).expect("configured");
    assert!(plugin.is_allowed(policy::Args::default()).await.is_err());
}

#[test]
fn an_authz_plugin_needs_an_endpoint_and_a_scheme_or_a_token() {
    let _e = clean();
    assert!(authz::new(authz::Args::default()).is_none());
    assert!(authz::new(authz::Args { url: Some(URL::default()), ..Default::default() }).is_none());
    assert!(authz::new(authz::Args { url: Some(URL::default()), auth_token: "tok".into(), ..Default::default() }).is_some());
}

#[tokio::test]
async fn an_authn_plugin_needs_an_endpoint_and_a_scheme_or_a_token() {
    let _e = clean();
    let stop = CancellationToken::new();
    assert!(authn::new(stop.clone(), authn::Args::default()).is_none());
    assert!(authn::new(stop.clone(), authn::Args { url: Some(URL::default()), ..Default::default() }).is_none());
    assert!(authn::new(stop.clone(), authn::Args { url: Some(URL::default()), auth_token: "tok".into(), ..Default::default() }).is_some());
    stop.cancel();
}

#[tokio::test]
async fn authenticating_fails_for_endpoints_that_cannot_be_called() {
    let _e = clean();
    let stop = CancellationToken::new();
    let role = arn::new_iam_role_arn("idmp-test", "").unwrap();
    // a URL value that spells no URL the HTTP client can parse
    let mut args = authn_args("http://127.0.0.1:1");
    args.url = Some(URL { scheme: "http".into(), host: "bad host".into(), path: "/hook".into(), ..Default::default() });
    let plugin = authn::new(stop.clone(), args).expect("configured");
    assert!(plugin.authenticate(role.clone(), "t").await.is_err());
    // a closed port: the request fails
    let plugin = authn::new(stop.clone(), authn_args(&closed_port_base().await)).expect("configured");
    assert!(plugin.authenticate(role, "t").await.is_err());
    stop.cancel();
}

#[tokio::test]
async fn authentication_responses_that_are_not_valid_documents_are_errors() {
    let _e = clean();
    let stop = CancellationToken::new();
    let role = arn::new_iam_role_arn("idmp-test", "").unwrap();
    let (closed, hook) = counting_hook();
    let server = HttpServer::start(|_, request| match request.query("token").as_deref() {
        Some("denied") => Resp::text(403, "not json"),
        Some("teapot") => Resp::text(418, "short and stout"),
        _ => Resp::empty(200),
    });
    let mut args = authn_args(&server.base());
    args.close_resp_fn = Some(hook);
    let plugin = authn::new(stop.clone(), args).expect("configured");
    assert!(plugin.authenticate(role.clone(), "denied").await.is_err());
    assert_eq!(plugin.authenticate(role, "teapot").await.err().unwrap().to_string(), "Invalid status code 418 from auth plugin");
    assert_eq!(closed.load(Ordering::SeqCst), 1, "only the response nobody reads goes to the close hook");
    stop.cancel();
}

#[tokio::test]
async fn the_connectivity_check_sends_the_token_and_hands_the_response_to_the_close_hook() {
    let _e = clean();
    let stop = CancellationToken::new();
    let server = HttpServer::start(|_, _| Resp::empty(200));
    let (closed, hook) = counting_hook();
    let mut args = authn_args(&server.base());
    args.auth_token = "tok".into();
    args.close_resp_fn = Some(hook);
    let plugin = authn::new(stop.clone(), args).expect("configured");
    assert!(plugin.check_connectivity(&CancellationToken::new()).await);
    assert_eq!(closed.load(Ordering::SeqCst), 1);
    assert!(server.requests().iter().any(|request| request.method == "HEAD" && request.header("authorization") == Some("tok")));
    stop.cancel();
}

#[tokio::test]
async fn an_authz_plugin_configuration_with_unknown_keys_or_urls_is_refused() {
    let _e = clean();
    let server = HttpServer::start(|_, _| Resp::empty(200));
    let mut unknown_key = cfg(&[&format!("policy_plugin url={}", server.base())]);
    unknown_key.get_mut(config::POLICY_PLUGIN_SUB_SYS).unwrap().get_mut("_").unwrap().set("nonsense", "1");
    assert!(authz::lookup_config(&unknown_key, None).await.err().unwrap().to_string().contains("nonsense"));
    // only http(s) endpoints are accepted
    assert!(authz::lookup_config(&cfg(&["policy_plugin url=ftp://127.0.0.1/decide"]), None).await.is_err());
    // an endpoint that is not there fails the validation request
    let gone = closed_port_base().await;
    assert!(authz::lookup_config(&cfg(&[&format!("policy_plugin url={gone}")]), None).await.is_err());
    // the response of the validation request goes to the close hook
    let (closed, hook) = counting_hook();
    authz::lookup_config(&cfg(&[&format!("policy_plugin url={}", server.base())]), Some(hook)).await.unwrap();
    assert_eq!(closed.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn an_empty_http2_setting_means_http2_off() {
    let _e = clean();
    let server = HttpServer::start(|_, _| Resp::empty(200));
    let mut server_config = cfg(&[&format!("policy_plugin url={}", server.base())]);
    server_config.get_mut(config::POLICY_PLUGIN_SUB_SYS).unwrap().get_mut("_").unwrap().set("enable_http2", "");
    assert!(authz::lookup_config(&server_config, None).await.is_ok());
}

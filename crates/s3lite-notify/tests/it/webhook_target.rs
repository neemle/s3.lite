//! The webhook target against an in-process HTTP server: request shape, authorization header forms, status handling,
//! offline detection, address defaults and the persistent queue (save while offline, replay, send from store).
use crate::common::{clean, dead_addr, ev, is_not_connected, server, wait_for, Server, TempDir};
use s3lite_bucket_rules::internal::event::{Event, STORE_EXTENSION, TargetID};
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_logger::internal::store::{self, Store};
use s3lite_notify::internal::event::target::{self, WebhookArgs, WebhookTarget};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

fn quiet() -> s3lite_logger::internal::logger::LogOnce {
    Arc::new(|_ctx, _err, _id, _kind| {})
}

fn args(url: &str) -> WebhookArgs {
    WebhookArgs { enable: true, endpoint: xnet::parse_httpurl(url).unwrap(), ..Default::default() }
}

fn target_for(url: &str, tweak: impl FnOnce(&mut WebhookArgs)) -> Arc<WebhookTarget> {
    let mut a = args(url);
    tweak(&mut a);
    target::new_webhook_target(CancellationToken::new(), "1", a, quiet(), None).unwrap()
}

fn only_request(srv: &Server) -> crate::common::Req {
    let r = srv.reqs.lock();
    assert_eq!(r.len(), 1, "exactly one request expected");
    r[0].clone()
}

#[test]
fn the_target_identity_is_its_id_and_the_webhook_name() {
    let _e = clean();
    let t = target_for("http://127.0.0.1:1/hook", |_| {});
    assert_eq!(t.id().string(), "1:webhook");
    assert_eq!(t.name(), "1:webhook");
    assert!(t.store().is_none(), "no queue directory, no store");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_event_is_posted_as_a_json_log_record() {
    let _e = clean();
    let srv = server(200);
    let t = target_for(&srv.url, |_| {});
    assert!(t.is_active().unwrap());
    t.save(ev("photos", "holiday%20pics/cat.png")).unwrap();
    let r = only_request(&srv);
    assert!(r.head.starts_with("POST /hook "), "head: {}", r.head);
    assert_eq!(r.header("content-type").as_deref(), Some("application/json"));
    assert!(r.header("authorization").is_none(), "no token, no authorization header");
    let v: serde_json::Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!(v["EventName"], "s3:ObjectCreated:Put");
    assert_eq!(v["Key"], "photos/holiday pics/cat.png", "the log key is bucket/unescaped object name");
    let rec = &v["Records"][0];
    assert_eq!(rec["eventName"], "s3:ObjectCreated:Put");
    assert_eq!(rec["s3"]["bucket"]["name"], "photos");
    assert_eq!(rec["s3"]["object"]["key"], "holiday%20pics/cat.png", "the record keeps the object key as it came");
    assert_eq!(v["Records"].as_array().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_authorization_header_follows_the_token_shape() {
    let _e = clean();
    let cases: [(&str, Option<&str>); 4] = [("secret", Some("Bearer secret")), ("Basic dXNlcjpwdw==", Some("Basic dXNlcjpwdw==")), ("a b c", None), ("", None)];
    for (token, want) in cases {
        let srv = server(200);
        let t = target_for(&srv.url, |a| a.auth_token = token.to_string());
        t.save(ev("b", "k")).unwrap();
        let got = only_request(&srv).header("authorization");
        assert_eq!(got.as_deref(), want, "token {token:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn non_success_statuses_are_errors_with_a_hint() {
    let _e = clean();
    let srv = server(200);
    let t = target_for(&srv.url, |_| {});
    t.save(ev("b", "ok")).unwrap();
    for ok in [201u16, 204, 299] {
        srv.status.store(ok, std::sync::atomic::Ordering::SeqCst);
        t.save(ev("b", "ok")).unwrap_or_else(|e| panic!("{ok} is a success: {e}"));
    }
    srv.status.store(403, std::sync::atomic::Ordering::SeqCst);
    let e = t.save(ev("b", "k")).unwrap_err().to_string();
    assert!(e.contains("returned '403 Forbidden', please check if your auth token is correctly set"), "{e}");
    for bad in [300u16, 404, 500] {
        srv.status.store(bad, std::sync::atomic::Ordering::SeqCst);
        let e = t.save(ev("b", "k")).unwrap_err().to_string();
        assert!(e.contains(&format!("returned '{bad} ")) && e.ends_with("please check your endpoint configuration"), "{bad}: {e}");
        assert!(!is_not_connected(&anyhow::anyhow!("{e}")), "an HTTP error status is not an offline target");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unreachable_endpoint_is_reported_as_not_connected() {
    let _e = clean();
    let t = target_for(&format!("http://{}/hook", dead_addr()), |_| {});
    let error = t.is_active().unwrap_err();
    assert!(is_not_connected(&error), "{error}");
    let error = t.save(ev("b", "k")).unwrap_err();
    assert!(is_not_connected(&error), "Save without a queue store surfaces the offline state: {error}");
}

#[test]
fn the_dial_address_gets_the_default_port_of_the_scheme() {
    let _e = clean();
    let cases = [("http://hooks.example.test/x", "hooks.example.test:80"), ("https://hooks.example.test/x", "hooks.example.test:443"), ("http://hooks.example.test:8080/x", "hooks.example.test:8080")];
    for (url, want) in cases {
        let t = target_for(url, |_| {});
        assert_eq!(t.addr, want, "{url}");
    }
}

#[test]
fn a_scheme_without_a_default_port_is_rejected_when_the_target_is_built() {
    let _e = clean();
    let mut a = args("http://h.example.test/x");
    a.endpoint.scheme = "ftp".to_string();
    let error = target::new_webhook_target(CancellationToken::new(), "1", a, quiet(), None).err().expect("ftp has no default port");
    assert_eq!(error.to_string(), "unsupported scheme");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_a_queue_directory_save_only_stores_and_the_replay_delivers() {
    let _e = clean();
    let directory = TempDir::new("webhook-queue");
    let srv = server(200);
    let t = target_for(&srv.url, |a| a.queue_dir = directory.path());
    let queue_dir = directory.0.join(format!("{}-webhook-1", target::STORE_PREFIX));
    assert!(queue_dir.is_dir(), "the queue store lives in <queue_dir>/<prefix>-webhook-<id>");
    t.save(ev("b", "queued")).unwrap();
    let state = t.store().expect("a queue directory means a store");
    assert_eq!(state.length(), 1);
    assert!(std::fs::read_dir(&queue_dir).unwrap().flatten().any(|f| f.file_name().to_string_lossy().ends_with(".event")));
    wait_for("the replay to deliver the stored event", || !srv.reqs.lock().is_empty() && t.store().unwrap().length() == 0);
    let v: serde_json::Value = serde_json::from_str(&srv.reqs.lock()[0].body).unwrap();
    assert_eq!(v["Key"], "b/queued");
    t.close().unwrap();
}

/// A target with a queue store but without the background replay task that `NewWebhookTarget` starts: the test drives
/// `SendFromStore` by hand, and a replay racing it for the same event file deletes it between the test's read and delete.
fn target_with_store_and_no_replay(url: &str, queue_dir: &str) -> Arc<WebhookTarget> {
    let store = store::new_queue_store::<Event>(queue_dir, 0, STORE_EXTENSION);
    store.open().unwrap();
    let cancel = CancellationToken::new();
    Arc::new(WebhookTarget {
        init_once: Default::default(),
        id: TargetID { id: "1".to_string(), name: "webhook".to_string() },
        args: args(url),
        transport: None,
        http_client: Default::default(),
        store: Some(Arc::new(store)),
        logger_once: quiet(),
        cancel: cancel.clone(),
        cancel_ch: cancel,
        addr: xnet::parse_httpurl(url).unwrap().host,
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stored_event_survives_a_failing_endpoint_and_goes_out_when_it_recovers() {
    let _e = clean();
    let directory = TempDir::new("webhook-recover");
    let srv = server(500);
    let t = target_with_store_and_no_replay(&srv.url, &directory.path());
    t.save(ev("b", "late")).unwrap();
    let key = t.store().unwrap().list_all().pop().unwrap();
    let error = t.send_from_store(key.clone()).unwrap_err().to_string();
    assert!(error.contains("please check your endpoint configuration"), "{error}");
    assert_eq!(t.store().unwrap().length(), 1, "a failed delivery keeps the event");
    srv.status.store(200, std::sync::atomic::Ordering::SeqCst);
    t.send_from_store(key.clone()).unwrap();
    assert_eq!(t.store().unwrap().length(), 0, "a delivered event leaves the store");
    t.send_from_store(key).unwrap();
    t.close().unwrap();
}

#[test]
fn a_queue_directory_that_cannot_be_created_fails_the_construction() {
    let _e = clean();
    let directory = TempDir::new("webhook-badqueue");
    let blocker = directory.0.join("file");
    std::fs::write(&blocker, b"x").unwrap();
    let mut a = args("http://127.0.0.1:1/hook");
    a.queue_dir = blocker.join("sub").to_string_lossy().to_string();
    let error = target::new_webhook_target(CancellationToken::new(), "1", a, quiet(), None).err().expect("a path below a file cannot be a directory");
    assert!(error.to_string().starts_with("unable to initialize the queue store of Webhook `1`: "), "{error}");
}

const CLIENT_CERTIFICATE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.crt");
const CLIENT_KEY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.key");

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_certificate_is_loaded_when_the_target_starts() {
    let _e = clean();
    let srv = server(200);
    let t = target_for(&srv.url, |a| {
        a.client_cert = CLIENT_CERTIFICATE.to_string();
        a.client_key = CLIENT_KEY.to_string();
    });
    assert!(t.is_active().unwrap());
    t.save(ev("b", "k")).unwrap();
    assert_eq!(srv.reqs.lock().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_certificate_that_cannot_be_read_fails_the_start() {
    let _e = clean();
    let srv = server(200);
    let t = target_for(&srv.url, |a| {
        a.client_cert = "/nonexistent/client.crt".to_string();
        a.client_key = CLIENT_KEY.to_string();
    });
    assert!(t.is_active().is_err());
    assert!(srv.reqs.lock().is_empty());
}

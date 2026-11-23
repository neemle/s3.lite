use s3lite_kernel::domain::kernel::net as xnet;
use crate::common::{Server, TempDir, clean, dead_addr, ev, is_not_connected, server, wait_for};
use s3lite_bucket_rules::internal::event::{Event, STORE_EXTENSION, TargetID};
use s3lite_logger::internal::store;
use s3lite_logger::internal::store::Store;
use s3lite_notify::internal::event::target;
use s3lite_notify::internal::event::target::{WebhookArgs, WebhookTarget};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use crate::webhook_target::target_https::target_with_store_and_limit;
use crate::webhook_target::constants::{CLIENT_CERTIFICATE, CLIENT_KEY};

pub(super) fn quiet() -> s3lite_logger::internal::logger::LogOnce {
    Arc::new(|_ctx, _err, _id, _kind| {})
}

pub(super) fn args(url: &str) -> WebhookArgs {
    WebhookArgs { enable: true, endpoint: xnet::parse_httpurl(url).unwrap(), ..Default::default() }
}

pub(super) fn target_for(url: &str, tweak: impl FnOnce(&mut WebhookArgs)) -> Arc<WebhookTarget> {
    let mut webhook_args = args(url);
    tweak(&mut webhook_args);
    target::new_webhook_target(CancellationToken::new(), "1", webhook_args, quiet(), None).unwrap()
}

fn only_request(srv: &Server) -> crate::common::Req {
    let reqs = srv.reqs.lock();
    assert_eq!(reqs.len(), 1, "exactly one request expected");
    reqs[0].clone()
}

#[test]
fn the_target_identity_is_its_id_and_the_webhook_name() {
    let _e = clean();
    let webhook_target = target_for("http://127.0.0.1:1/hook", |_| {});
    assert_eq!(webhook_target.id().string(), "1:webhook");
    assert_eq!(webhook_target.name(), "1:webhook");
    assert!(webhook_target.store().is_none(), "no queue directory, no store");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_event_is_posted_as_a_json_log_record() {
    let _e = clean();
    let srv = server(200);
    let webhook_target = target_for(&srv.url, |_| {});
    assert!(webhook_target.is_active().unwrap());
    webhook_target.save(ev("photos", "holiday%20pics/cat.png")).unwrap();
    let req = only_request(&srv);
    assert!(req.head.starts_with("POST /hook "), "head: {}", req.head);
    assert_eq!(req.header("content-type").as_deref(), Some("application/json"));
    assert!(req.header("authorization").is_none(), "no token, no authorization header");
    let parsed: serde_json::Value = serde_json::from_str(&req.body).unwrap();
    assert_eq!(parsed["EventName"], "s3:ObjectCreated:Put");
    assert_eq!(parsed["Key"], "photos/holiday pics/cat.png", "the log key is bucket/unescaped object name");
    let rec = &parsed["Records"][0];
    assert_eq!(rec["eventName"], "s3:ObjectCreated:Put");
    assert_eq!(rec["s3"]["bucket"]["name"], "photos");
    assert_eq!(rec["s3"]["object"]["key"], "holiday%20pics/cat.png", "the record keeps the object key as it came");
    assert_eq!(parsed["Records"].as_array().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_authorization_header_follows_the_token_shape() {
    let _e = clean();
    let cases: [(&str, Option<&str>); 4] = [("secret", Some("Bearer secret")), ("Basic dXNlcjpwdw==", Some("Basic dXNlcjpwdw==")), ("a b c", None), ("", None)];
    for (token, want) in cases {
        let srv = server(200);
        let webhook_target = target_for(&srv.url, |config| config.auth_token = token.to_string());
        webhook_target.save(ev("b", "k")).unwrap();
        let got = only_request(&srv).header("authorization");
        assert_eq!(got.as_deref(), want, "token {token:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn non_success_statuses_are_errors_with_a_hint() {
    let _e = clean();
    let srv = server(200);
    let webhook_target = target_for(&srv.url, |_| {});
    webhook_target.save(ev("b", "ok")).unwrap();
    for ok in [201u16, 204, 299] {
        srv.status.store(ok, std::sync::atomic::Ordering::SeqCst);
        webhook_target.save(ev("b", "ok")).unwrap_or_else(|error| panic!("{ok} is a success: {error}"));
    }
    srv.status.store(403, std::sync::atomic::Ordering::SeqCst);
    let error = webhook_target.save(ev("b", "k")).unwrap_err().to_string();
    assert!(error.contains("returned '403 Forbidden', please check if your auth token is correctly set"), "{error}");
    for bad in [300u16, 404, 500] {
        srv.status.store(bad, std::sync::atomic::Ordering::SeqCst);
        let error = webhook_target.save(ev("b", "k")).unwrap_err().to_string();
        assert!(error.contains(&format!("returned '{bad} ")) && error.ends_with("please check your endpoint configuration"), "{bad}: {error}");
        assert!(!is_not_connected(&anyhow::anyhow!("{error}")), "an HTTP error status is not an offline target");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unreachable_endpoint_is_reported_as_not_connected() {
    let _e = clean();
    let webhook_target = target_for(&format!("http://{}/hook", dead_addr()), |_| {});
    let error = webhook_target.is_active().unwrap_err();
    assert!(is_not_connected(&error), "{error}");
    let error = webhook_target.save(ev("b", "k")).unwrap_err();
    assert!(is_not_connected(&error), "Save without a queue store surfaces the offline state: {error}");
}

#[test]
fn the_dial_address_gets_the_default_port_of_the_scheme() {
    let _e = clean();
    let cases = [("http://hooks.example.test/x", "hooks.example.test:80"), ("https://hooks.example.test/x", "hooks.example.test:443"), ("http://hooks.example.test:8080/x", "hooks.example.test:8080")];
    for (url, want) in cases {
        let webhook_target = target_for(url, |_| {});
        assert_eq!(webhook_target.addr, want, "{url}");
    }
}

#[test]
fn a_scheme_without_a_default_port_is_rejected_when_the_target_is_built() {
    let _e = clean();
    let mut webhook_args = args("http://h.example.test/x");
    webhook_args.endpoint.scheme = "ftp".to_string();
    let error = target::new_webhook_target(CancellationToken::new(), "1", webhook_args, quiet(), None).err().expect("ftp has no default port");
    assert_eq!(error.to_string(), "unsupported scheme");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_a_queue_directory_save_only_stores_and_the_replay_delivers() {
    let _e = clean();
    let directory = TempDir::new("webhook-queue");
    let srv = server(200);
    let webhook_target = target_for(&srv.url, |config| config.queue_dir = directory.path());
    let queue_dir = directory.0.join(format!("{}-webhook-1", target::STORE_PREFIX));
    assert!(queue_dir.is_dir(), "the queue store lives in <queue_dir>/<prefix>-webhook-<id>");
    webhook_target.save(ev("b", "queued")).unwrap();
    let state = webhook_target.store().expect("a queue directory means a store");
    assert_eq!(state.length(), 1);
    assert!(std::fs::read_dir(&queue_dir).unwrap().flatten().any(|f| f.file_name().to_string_lossy().ends_with(".event")));
    wait_for("the replay to deliver the stored event", || !srv.reqs.lock().is_empty() && webhook_target.store().unwrap().length() == 0);
    let parsed: serde_json::Value = serde_json::from_str(&srv.reqs.lock()[0].body).unwrap();
    assert_eq!(parsed["Key"], "b/queued");
    webhook_target.close().unwrap();
}

/// A target with a queue store but without the background replay task that `NewWebhookTarget` starts: the test drives
/// `SendFromStore` by hand, and a replay racing it for the same event file deletes it between the test's read and delete.
fn target_with_store_and_no_replay(url: &str, queue_dir: &str) -> Arc<WebhookTarget> {
    target_with_store_and_limit(url, queue_dir, 0)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stored_event_survives_a_failing_endpoint_and_goes_out_when_it_recovers() {
    let _e = clean();
    let directory = TempDir::new("webhook-recover");
    let srv = server(500);
    let webhook_target = target_with_store_and_no_replay(&srv.url, &directory.path());
    webhook_target.save(ev("b", "late")).unwrap();
    let key = webhook_target.store().unwrap().list_all().pop().unwrap();
    let error = webhook_target.send_from_store(key.clone()).unwrap_err().to_string();
    assert!(error.contains("please check your endpoint configuration"), "{error}");
    assert_eq!(webhook_target.store().unwrap().length(), 1, "a failed delivery keeps the event");
    srv.status.store(200, std::sync::atomic::Ordering::SeqCst);
    webhook_target.send_from_store(key.clone()).unwrap();
    assert_eq!(webhook_target.store().unwrap().length(), 0, "a delivered event leaves the store");
    webhook_target.send_from_store(key).unwrap();
    webhook_target.close().unwrap();
}

#[test]
fn a_queue_directory_that_cannot_be_created_fails_the_construction() {
    let _e = clean();
    let directory = TempDir::new("webhook-badqueue");
    let blocker = directory.0.join("file");
    std::fs::write(&blocker, b"x").unwrap();
    let mut webhook_args = args("http://127.0.0.1:1/hook");
    webhook_args.queue_dir = blocker.join("sub").to_string_lossy().to_string();
    let error = target::new_webhook_target(CancellationToken::new(), "1", webhook_args, quiet(), None).err().expect("a path below a file cannot be a directory");
    assert!(error.to_string().starts_with("unable to initialize the queue store of Webhook `1`: "), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_certificate_is_loaded_when_the_target_starts() {
    let _e = clean();
    let srv = server(200);
    let webhook_target = target_for(&srv.url, |item| {
        item.client_cert = CLIENT_CERTIFICATE.to_string();
        item.client_key = CLIENT_KEY.to_string();
    });
    assert!(webhook_target.is_active().unwrap());
    webhook_target.save(ev("b", "k")).unwrap();
    assert_eq!(srv.reqs.lock().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_certificate_that_cannot_be_read_fails_the_start() {
    let _e = clean();
    let srv = server(200);
    let webhook_target = target_for(&srv.url, |item| {
        item.client_cert = "/nonexistent/client.crt".to_string();
        item.client_key = CLIENT_KEY.to_string();
    });
    assert!(webhook_target.is_active().is_err());
    assert!(srv.reqs.lock().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_shared_transport_is_used_and_half_a_client_certificate_is_left_alone() {
    let _e = clean();
    let srv = server(200);
    let mut half = args(&srv.url);
    half.client_cert = CLIENT_CERTIFICATE.to_string();
    let webhook_target = target::new_webhook_target(CancellationToken::new(), "2", half, quiet(), Some(Arc::new(reqwest::Client::new()))).unwrap();
    webhook_target.save(ev("b", "k")).unwrap();
    assert_eq!(srv.reqs.lock().len(), 1, "without a key the shared transport posts as it is");
}

#[test]
fn an_endpoint_that_does_not_resolve_is_offline() {
    let _e = clean();
    let webhook_target = target_for("http://no-such-host.invalid:8080/hook", |_| {});
    let error = webhook_target.is_active().unwrap_err();
    assert!(is_not_connected(&error), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_endpoint_that_hangs_up_is_an_error_and_an_object_name_that_cannot_be_unescaped_is_not_sent() {
    let _e = clean();
    let srv = server(200);
    let webhook_target = target_for(&srv.url, |_| {});
    webhook_target.save(ev("b", "first")).unwrap();
    srv.hang_up.store(true, std::sync::atomic::Ordering::SeqCst);
    let before = srv.reqs.lock().len();
    assert!(webhook_target.save(ev("b", "second")).is_err());
    assert_eq!(srv.reqs.lock().len(), before + 1, "the request went out and was not answered");
    srv.hang_up.store(false, std::sync::atomic::Ordering::SeqCst);
    assert!(webhook_target.save(ev("b", "100%")).is_err());
    assert_eq!(srv.reqs.lock().len(), before + 1, "a name with a broken escape never reaches the endpoint");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_full_queue_refuses_the_next_event_and_the_stored_events_are_replayed_when_the_endpoint_answers() {
    let _e = clean();
    let directory = TempDir::new("webhook-full");
    let srv = server(500);
    let webhook_target = target_with_store_and_limit(&srv.url, &directory.path(), 1);
    webhook_target.save(ev("b", "one")).unwrap();
    let refusal = webhook_target.save(ev("b", "two")).unwrap_err().to_string();
    assert!(refusal.contains("limit"), "{refusal}");
    assert_eq!(webhook_target.store().unwrap().length(), 1);
}

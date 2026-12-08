use super::{WebhookArgs, WebhookTarget, new_webhook_target};
use crate::internal::event::target::test_queue_directory::QueueDirectory;
use crate::internal::{event, store};
use crate::pkg::net::parse_httpurl;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use s3lite_logger::internal::store::Store;
use std::collections::VecDeque;
use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

fn args(endpoint: &str) -> WebhookArgs {
    WebhookArgs {
        enable: true,
        endpoint: parse_httpurl(endpoint).unwrap(),
        auth_token: "fixture-token".into(),
        ..Default::default()
    }
}

fn target(args: WebhookArgs) -> Arc<WebhookTarget> {
    args.ensure_valid().unwrap();
    new_webhook_target(CancellationToken::new(), "archive", args, Arc::new(|_, _, _, _| {}), None).unwrap()
}

fn record() -> event::Event {
    let mut record = event::Event { event_name: event::OBJECT_CREATED_PUT, ..Default::default() };
    record.s3.bucket.name = "reports".into();
    record.s3.object.key = "weekly%20archive.csv".into();
    record
}

fn assert_request(request: reqwest::RequestBuilder, expected: &Value) {
    let request = request.build().unwrap();
    assert_eq!(request.method(), Method::POST);
    assert_eq!(request.url().as_str(), "https://events.example/notifications");
    assert_eq!(request.headers()[reqwest::header::AUTHORIZATION], "Bearer fixture-token");
    let data = request.body().and_then(reqwest::Body::as_bytes).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(data).unwrap(), *expected);
}

#[test]
fn webhook_checks_resolved_addresses_in_order_and_delivers_after_reaching_one() {
    let first = "192.0.2.10:443".parse::<SocketAddr>().unwrap();
    let second = "192.0.2.11:443".parse::<SocketAddr>().unwrap();
    let attempts = Arc::new(Mutex::new(Vec::new()));
    let dialed = Arc::clone(&attempts);
    let mut target = target(args("https://events.example/notifications"));
    let io = &mut Arc::get_mut(&mut target).unwrap().io;
    io.resolve = Box::new(move |address| {
        assert_eq!(address, "events.example:443");
        Ok(vec![first, second])
    });
    io.connect = Box::new(move |address| {
        dialed.lock().unwrap().push(address);
        if address == first {
            return Err(io::Error::from(io::ErrorKind::ConnectionRefused).into());
        }
        assert_eq!(address, second);
        Ok(())
    });
    let event = record();
    let expected = json!({
        "EventName": "s3:ObjectCreated:Put",
        "Key": "reports/weekly archive.csv",
        "Records": [&event],
    });
    io.post = Box::new(move |request| {
        assert_request(request, &expected);
        Ok(StatusCode::ACCEPTED)
    });

    target.save(event).unwrap();
    assert!(target.is_active().unwrap());
    assert_eq!(*attempts.lock().unwrap(), [first, second, first, second]);

    target.close().unwrap();
    assert_eq!(target.is_active().unwrap_err().downcast_ref(), Some(&store::StoreError::NotConnected));
}

#[test]
fn webhook_reports_offline_endpoints_and_dns_results_without_an_address() {
    let mut target = target(args("http://events.example:8080/notifications"));
    let io = &mut Arc::get_mut(&mut target).unwrap().io;
    io.resolve = Box::new(|address| {
        assert_eq!(address, "events.example:8080");
        Ok(vec!["192.0.2.10:8080".parse().unwrap()])
    });
    io.connect = Box::new(|_| Err(io::Error::from(io::ErrorKind::ConnectionRefused).into()));
    assert_eq!(target.check_active().unwrap_err().downcast_ref(), Some(&store::StoreError::NotConnected));

    let io = &mut Arc::get_mut(&mut target).unwrap().io;
    io.resolve = Box::new(|_| Ok(Vec::new()));
    io.connect = Box::new(|_| panic!("a probe must have an address"));
    assert_eq!(target.check_active().unwrap_err().to_string(), "no address");
}

#[test]
fn webhook_replay_keeps_undelivered_records_and_removes_only_an_accepted_record() {
    let directory = QueueDirectory::new();
    let queue = store::new_queue_store::<event::Event>(&directory.path().to_string_lossy(), 8, event::STORE_EXTENSION);
    queue.open().unwrap();
    let event = record();
    let expected = json!({
        "EventName": "s3:ObjectCreated:Put",
        "Key": "reports/weekly archive.csv",
        "Records": [&event],
    });
    let mut target = target(args("https://events.example/notifications"));
    let target_mut = Arc::get_mut(&mut target).unwrap();
    target_mut.store = Some(Arc::new(queue));
    target_mut.io.resolve = Box::new(|_| Ok(vec!["192.0.2.10:443".parse().unwrap()]));
    target_mut.io.connect = Box::new(|_| Ok(()));
    let replies = Mutex::new(VecDeque::from([
        Err(io::Error::from(io::ErrorKind::ConnectionRefused).into()),
        Ok(StatusCode::TOO_MANY_REQUESTS),
        Ok(StatusCode::ACCEPTED),
    ]));
    target_mut.io.post = Box::new(move |request| {
        assert_request(request, &expected);
        replies.lock().unwrap().pop_front().expect("one delivery attempt per replay")
    });

    let replay = target.as_ref() as &dyn store::Target;
    assert_eq!(replay.name(), "archive:webhook");
    target.save(event).unwrap();
    let queue = target.store().unwrap();
    let [key]: [_; 1] = queue.list_all().try_into().unwrap();
    let offline = replay.send_from_store(key.clone()).unwrap_err();
    assert_eq!(offline.downcast_ref(), Some(&store::StoreError::NotConnected));
    assert_eq!(queue.length(), 1);
    let refused = replay.send_from_store(key.clone()).unwrap_err();
    assert!(refused.to_string().contains("429 Too Many Requests"));
    assert_eq!(queue.length(), 1);

    replay.send_from_store(key.clone()).unwrap();
    assert_eq!(queue.length(), 0);
    replay.send_from_store(key).unwrap();
}

#[test]
fn webhook_settings_require_an_endpoint_and_complete_certificate_paths() {
    assert!(WebhookArgs::default().ensure_valid().is_ok());
    let missing = WebhookArgs { enable: true, ..Default::default() };
    assert_eq!(missing.ensure_valid().unwrap_err().to_string(), "endpoint empty");
    let mut settings = args("http://127.0.0.1/notifications");
    settings.queue_dir = "queue/events".into();
    assert_eq!(settings.ensure_valid().unwrap_err().to_string(), "queueDir path should be absolute");
    settings.queue_dir.clear();
    for (cert, key) in [("client.crt", ""), ("", "client.key")] {
        settings.client_cert = cert.into();
        settings.client_key = key.into();
        assert_eq!(settings.ensure_valid().unwrap_err().to_string(), "cert and key must be specified as a pair");
    }
    let target = target(args("http://127.0.0.1/notifications"));
    assert_eq!(target.addr, "127.0.0.1:80");
    assert_eq!((target.io.resolve)(&target.addr).unwrap(), ["127.0.0.1:80".parse::<SocketAddr>().unwrap()]);
}

#[tokio::test]
async fn webhook_creates_its_queue_and_reports_an_unusable_directory() {
    let directory = QueueDirectory::new();
    let settings = WebhookArgs {
        queue_dir: directory.path().to_string_lossy().into_owned(),
        queue_limit: 8,
        ..args("https://events.example/notifications")
    };
    let target = target(settings.clone());
    assert!(directory.path().join("s3lite-webhook-archive").is_dir());
    assert_eq!(target.store().unwrap().length(), 0);
    target.close().unwrap();

    let blocker = directory.path().join("settings.json");
    std::fs::write(&blocker, "{}").unwrap();
    let settings = WebhookArgs { queue_dir: blocker.to_string_lossy().into_owned(), ..settings };
    let error = new_webhook_target(CancellationToken::new(), "archive", settings, Arc::new(|_, _, _, _| {}), None)
        .err().unwrap();
    assert!(error.to_string().contains("unable to initialize the queue store of Webhook `archive`"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn webhook_loads_a_client_certificate_before_probing_the_endpoint() {
    let settings = WebhookArgs {
        client_cert: concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/valid.crt").into(),
        client_key: concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/valid.key").into(),
        ..args("https://events.example/notifications")
    };
    let mut configured = target(settings.clone());
    let io = &mut Arc::get_mut(&mut configured).unwrap().io;
    io.resolve = Box::new(|_| Ok(vec!["192.0.2.10:443".parse().unwrap()]));
    io.connect = Box::new(|_| Ok(()));
    configured.init().unwrap();
    assert!(configured.http_client.read().is_some());
    configured.close().unwrap();

    let directory = QueueDirectory::new();
    let mut invalid = target(WebhookArgs {
        client_cert: directory.path().join("missing.crt").to_string_lossy().into_owned(),
        ..settings
    });
    Arc::get_mut(&mut invalid).unwrap().io.resolve = Box::new(|_| panic!("a missing certificate stops initialization"));
    let error = invalid.init().unwrap_err();
    assert!(error.to_string().contains("Unable to read the public key"), "{error:#}");
    assert!(invalid.http_client.read().is_none());
}

#[test]
fn webhook_without_a_complete_identity_uses_the_shared_http_client() {
    let directory = QueueDirectory::new();
    let settings = WebhookArgs {
        client_cert: directory.path().join("missing.crt").to_string_lossy().into_owned(),
        ..args("https://events.example/notifications")
    };
    let mut destination = new_webhook_target(
        CancellationToken::new(), "archive", settings, Arc::new(|_, _, _, _| {}),
        Some(Arc::new(reqwest::Client::new())),
    ).unwrap();
    let io = &mut Arc::get_mut(&mut destination).unwrap().io;
    io.resolve = Box::new(|_| Ok(vec!["192.0.2.10:443".parse().unwrap()]));
    io.connect = Box::new(|_| Ok(()));

    assert!(destination.is_active().unwrap());
    assert!(destination.http_client.read().is_some());
    destination.close().unwrap();
}

// The resolver of the endpoint can fail on its own, before any address exists: the probe reports the target as
// offline and no address is dialed.
#[test]
fn a_webhook_endpoint_the_resolver_refuses_keeps_the_target_offline() {
    let mut target = target(args("https://events.example/notifications"));
    let io = &mut Arc::get_mut(&mut target).unwrap().io;
    io.resolve = Box::new(|address| {
        assert_eq!(address, "events.example:443");
        Err(io::Error::from(io::ErrorKind::AddrNotAvailable).into())
    });
    io.connect = Box::new(|_| panic!("an endpoint without an address must not be dialed"));

    let error = target.check_active().unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}

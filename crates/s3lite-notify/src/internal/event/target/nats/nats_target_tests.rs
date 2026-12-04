use super::super::nats_transport::Connection;
use super::super::new_nats_target;
use super::{NATSArgs, NATSTarget, nats_block};
use crate::internal::{event, store};
use crate::pkg::net::parse_host;
use async_nats::client::{PublishError, PublishErrorKind};
use async_nats::jetstream::context::{PublishError as StreamError, PublishErrorKind as StreamErrorKind};
use async_nats::{ConnectError, ConnectErrorKind};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[path = "nats_target_tests/broker.rs"]
mod broker;

use broker::{Broker, Delivery};

#[test]
fn directly_sending_an_event_before_connecting_returns_not_connected() {
    let args = args();
    args.ensure_valid().unwrap();
    let target = new_nats_target("archive", args, Arc::new(|_, _, _, _| {})).unwrap();

    let error = target.send(created_event()).unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}

#[test]
fn the_first_save_reports_a_refused_nats_connection_as_offline() {
    let mut target = NATSTarget::new("archive", args(), Arc::new(|_, _, _, _| {}), None);
    target.dial = Arc::new(|_, address| {
        assert_eq!(address, "broker.example:4222");
        Err(io::Error::from(io::ErrorKind::ConnectionRefused).into())
    });

    let error = target.save(created_event()).unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}

#[test]
fn configured_nats_ping_interval_reaches_the_sdk_options() {
    // ConnectOptions exposes its timer setting through Debug, without opening a connection.
    let mut nats_args = args();
    nats_args.ping_interval = 25_000_000_000;
    let options = nats_args.connect_options().unwrap();

    assert!(format!("{options:?}").contains(r#""ping_interval": 25s"#));
}

#[test]
fn enabled_nats_targets_require_an_address_subject_and_complete_credential_pairs() {
    type InvalidConfig = (&'static str, fn(&mut NATSArgs));
    let cases: [InvalidConfig; 7] = [
        ("empty address", |args| args.address = Default::default()),
        ("empty subject", |args| args.subject.clear()),
        ("cert and key must be specified as a pair", |args| {
            args.client_cert = "client.pem".into()
        }),
        ("cert and key must be specified as a pair", |args| {
            args.client_key = "client.key".into()
        }),
        ("username and password must be specified as a pair", |args| {
            args.username = "username".into()
        }),
        ("username and password must be specified as a pair", |args| {
            args.password = "password".into()
        }),
        ("queueDir path should be absolute", |args| {
            args.queue_dir = "relative/queue".into()
        }),
    ];

    for (expected, change) in cases {
        let mut cfg = args();
        change(&mut cfg);
        assert_eq!(cfg.ensure_valid().unwrap_err().to_string(), expected);
    }
    assert!(NATSArgs::default().ensure_valid().is_ok());
}

#[test]
fn nats_handshake_first_keeps_the_requested_root_and_client_certificates() {
    let mut cfg = args();
    cfg.tls_handshake_first = true;
    cfg.cert_authority = "root.pem".into();
    cfg.client_cert = "client.pem".into();
    cfg.client_key = "client.key".into();
    cfg.username = "fixture-user".into();
    cfg.password = "fixture-password".into();
    cfg.ensure_valid().unwrap();

    let options = format!("{:?}", cfg.connect_options().unwrap());

    for expected in [
        r#""tls_required": true"#,
        r#""tls_first": true"#,
        r#""certificates": ["root.pem"]"#,
        r#""client_cert": Some("client.pem")"#,
        r#""client_key": Some("client.key")"#,
    ] {
        assert!(options.contains(expected), "{expected} was absent");
    }
}

#[test]
fn nats_tls_modes_require_the_sdk_to_use_tls() {
    for (secure, tls, skip_verify) in [(true, false, false), (false, true, false), (false, true, true)] {
        let cfg = NATSArgs {
            secure,
            tls,
            tls_skip_verify: skip_verify,
            ..args()
        };
        let options = format!("{:?}", cfg.connect_options().unwrap());
        assert!(options.contains(r#""tls_required": true"#));
        assert!(options.contains(r#""tls_first": false"#));
    }
}

#[tokio::test]
async fn a_missing_nats_credentials_file_is_reported_before_dialing() {
    let directory = ScratchDir::new();
    let path = directory.path().join("missing.creds");
    let mut cfg = args();
    cfg.user_credentials = path.to_string_lossy().into_owned();
    let mut target = NATSTarget::new("archive", cfg, silent_logger(), None);
    target.dial = Arc::new(|_, _| panic!("dialed before loading credentials"));

    let error = target.check_active().unwrap_err();

    assert!(error.downcast_ref::<io::Error>().is_some());
    assert!(error.to_string().contains("missing.creds"));
}

#[tokio::test]
async fn a_nats_credentials_file_with_a_user_jwt_and_seed_allows_dialing() {
    let directory = ScratchDir::new();
    let creds_path = directory.path().join("archive.creds");
    std::fs::write(&creds_path, nats_test_credentials()).unwrap();
    let mut cfg = args();
    cfg.user_credentials = creds_path.to_string_lossy().into_owned();
    let (target, broker) = connected_target(cfg);

    target.save(created_event()).unwrap();

    let state = broker.0.lock().unwrap();
    assert_eq!(state.deliveries.len(), 1);
    assert_eq!(state.deliveries[0].subject, "objects.created");
}

fn nats_test_credentials() -> String {
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use nkeys::KeyPair;

    let issuer = KeyPair::new_account();
    let user = KeyPair::new_user();
    let header = URL_SAFE_NO_PAD.encode(br#"{"typ":"JWT","alg":"ed25519-nkey"}"#);
    let claims = serde_json::json!({
        "iss": issuer.public_key(), "sub": user.public_key(),
        "nats": {"type": "user", "version": 2},
    });
    let message = format!(
        "{header}.{}",
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims).unwrap())
    );
    let signature = URL_SAFE_NO_PAD.encode(issuer.sign(message.as_bytes()).unwrap());
    let seed = user.seed().unwrap();
    format!(
        concat!(
            "-----BEGIN NATS USER JWT-----\n{message}.{signature}\n------END NATS USER JWT------\n\n",
            "-----BEGIN USER NKEY SEED-----\n{seed}\n------END USER NKEY SEED------\n",
        ),
        message = message,
        signature = signature,
        seed = seed
    )
}

#[test]
fn synchronous_close_flushes_a_connection_opened_on_the_runtime() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let broker = Broker::default();
    let dialed: Connection = Arc::new(broker.clone());
    let mut target = NATSTarget::new("archive", args(), Arc::new(|_, _, _, _| {}), None);
    target.dial = Arc::new(move |_, _| nats_block(std::future::ready(Ok(dialed.clone()))));
    runtime.block_on(async { assert!(target.is_active().unwrap()) });
    assert!(tokio::runtime::Handle::try_current().is_err());

    target.close().unwrap();

    assert!(target.quit_ch.is_cancelled());
    assert_eq!(broker.0.lock().unwrap().flushes, 1);
}

#[tokio::test]
async fn closing_a_nats_target_releases_the_connection_and_stops_delivery() {
    for settings in [args(), jetstream_args()] {
        let (target, broker) = connected_target(settings);
        target.save(created_event()).unwrap();

        target.close().unwrap();

        assert_not_connected(target.send(created_event()).unwrap_err());
        assert_not_connected(target.check_active().unwrap_err());
        assert_not_connected(target.save(created_event()).unwrap_err());
        target.close().unwrap();
        let state = broker.0.lock().unwrap();
        assert_eq!(state.deliveries.len(), 1);
        assert_eq!(state.flushes, 1);
    }
}

#[test]
fn an_offline_target_dials_again_then_lets_the_sdk_reconnect() {
    let broker = Broker::default();
    let dialed: Connection = Arc::new(broker.clone());
    let dial_count = Arc::new(AtomicUsize::new(0));
    let calls = dial_count.clone();
    let mut target = NATSTarget::new("archive", args(), silent_logger(), None);
    target.dial = Arc::new(move |_, _| {
        if calls.fetch_add(1, Ordering::Relaxed) == 0 {
            return Err(io::Error::from(io::ErrorKind::ConnectionRefused).into());
        }
        Ok(dialed.clone())
    });

    assert_not_connected(target.check_active().unwrap_err());
    target.check_active().unwrap();
    broker.0.lock().unwrap().disconnected = true;
    assert_not_connected(target.check_active().unwrap_err());
    broker.0.lock().unwrap().disconnected = false;
    target.check_active().unwrap();

    assert_eq!(dial_count.load(Ordering::Relaxed), 2);
}

#[test]
fn an_authorization_error_reaches_the_caller_and_logger() {
    let entries = Arc::new(Mutex::new(Vec::new()));
    let logged = entries.clone();
    let logger = Arc::new(
        move |_: &s3lite_ctx::Ctx, error: Option<&anyhow::Error>, id: &str, _: &[&str]| {
            logged.lock().unwrap().push((id.to_owned(), error.unwrap().to_string()));
        },
    );
    let mut target = NATSTarget::new("archive", args(), logger, None);
    target.dial = Arc::new(|_, _| Err(ConnectError::new(ConnectErrorKind::AuthorizationViolation)));

    let error = target.is_active().unwrap_err();
    assert_eq!(
        error.downcast_ref::<ConnectError>().unwrap().kind(),
        ConnectErrorKind::AuthorizationViolation
    );
    assert_eq!(
        *entries.lock().unwrap(),
        [("archive:nats".to_owned(), "authorization violation".to_owned())]
    );
}

#[test]
fn nats_save_publishes_the_requested_subject_and_unescaped_object_key() {
    let (target, broker) = connected_target(args());
    let mut event = created_event();
    event.s3.object.key = "daily%20reports/summary".into();

    target.save(event).unwrap();

    let state = broker.0.lock().unwrap();
    let [delivery] = state.deliveries.as_slice() else {
        panic!("expected one published event")
    };
    assert_eq!(delivery.subject, "objects.created");
    assert!(!delivery.jetstream);
    let payload: serde_json::Value = serde_json::from_slice(&delivery.payload).unwrap();
    assert_eq!(payload["EventName"], "s3:ObjectCreated:Put");
    assert_eq!(payload["Key"], "archive/daily reports/summary");
    assert_eq!(payload["Records"].as_array().unwrap().len(), 1);
    assert_eq!(payload["Records"][0]["s3"]["object"]["key"], "daily%20reports/summary");
}

#[test]
fn a_rejected_plain_publish_keeps_the_sdk_error() {
    let (target, broker) = connected_target(args());
    broker.0.lock().unwrap().plain_error = Some(PublishErrorKind::MaxPayloadExceeded);

    let error = target.save(created_event()).unwrap_err();

    assert_eq!(
        error.downcast_ref::<PublishError>().unwrap().kind(),
        PublishErrorKind::MaxPayloadExceeded
    );
    assert!(broker.0.lock().unwrap().deliveries.is_empty());
}

#[test]
fn jetstream_save_waits_for_acknowledgement() {
    let (target, broker) = connected_target(jetstream_args());

    target.save(created_event()).unwrap();

    let state = broker.0.lock().unwrap();
    let [Delivery { subject, jetstream, .. }] = state.deliveries.as_slice() else {
        panic!("expected one publish")
    };
    assert_eq!(subject, "objects.created");
    assert!(*jetstream);
    assert_eq!(state.acks, 1);
}

#[test]
fn jetstream_reports_a_submission_error_without_waiting_for_an_ack() {
    let (target, broker) = connected_target(jetstream_args());
    broker.0.lock().unwrap().stream_error = Some(StreamErrorKind::MaxPayloadExceeded);

    let error = target.save(created_event()).unwrap_err();

    assert_eq!(
        error.downcast_ref::<StreamError>().unwrap().kind(),
        StreamErrorKind::MaxPayloadExceeded
    );
    assert_eq!(broker.0.lock().unwrap().acks, 0);
}

#[test]
fn jetstream_reports_a_lost_acknowledgement() {
    let (target, broker) = connected_target(jetstream_args());
    broker.0.lock().unwrap().ack_error = Some(StreamErrorKind::TimedOut);

    let error = target.save(created_event()).unwrap_err();

    assert_eq!(
        error.downcast_ref::<StreamError>().unwrap().kind(),
        StreamErrorKind::TimedOut
    );
    assert_eq!(broker.0.lock().unwrap().acks, 1);
}

#[test]
fn close_cancels_a_target_that_has_never_dialed() {
    let target = new_nats_target("archive", args(), silent_logger()).unwrap();

    target.close().unwrap();

    assert!(target.quit_ch.is_cancelled());
    assert!(target.store().is_none());
    assert_eq!(target.name(), "archive:nats");
}

#[tokio::test]
async fn the_constructor_opens_the_configured_queue() {
    let directory = ScratchDir::new();
    let mut cfg = args();
    cfg.queue_dir = directory.path().to_string_lossy().into_owned();
    cfg.queue_limit = 10;
    cfg.ensure_valid().unwrap();
    let target = new_nats_target("archive", cfg, silent_logger()).unwrap();

    let queue = target.store().unwrap();
    assert_eq!(queue.length(), 0);
    let entries = std::fs::read_dir(directory.path())
        .unwrap()
        .collect::<io::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(entries.len(), 1);
    assert!(entries[0].file_name().to_string_lossy().ends_with("-nats-archive"));
    assert!(entries[0].file_type().unwrap().is_dir());
    target.close().unwrap();
}

#[test]
fn a_file_in_the_queue_path_prevents_starting_the_target() {
    let directory = ScratchDir::new();
    let regular_file = directory.path().join("occupied");
    std::fs::write(&regular_file, "existing file").unwrap();
    let mut cfg = args();
    cfg.queue_dir = regular_file.to_string_lossy().into_owned();

    let error = new_nats_target("archive", cfg, silent_logger()).err().unwrap();

    assert!(
        error
            .to_string()
            .contains("unable to initialize the queue store of NATS `archive`")
    );
    assert_eq!(std::fs::read_to_string(regular_file).unwrap(), "existing file");
}

#[test]
fn nats_replay_keeps_a_failed_event_and_removes_it_after_delivery() {
    use store::{Store, Target};

    let directory = ScratchDir::new();
    let queue = Arc::new(store::new_queue_store::<event::Event>(
        &directory.path().to_string_lossy(),
        10,
        event::STORE_EXTENSION,
    ));
    queue.open().unwrap();
    let (mut target, broker) = connected_target(args());
    target.store = Some(queue.clone());
    assert_eq!(Target::name(&target), "archive:nats");

    target.save(created_event()).unwrap();
    let [key]: [store::Key; 1] = queue.list_all().try_into().unwrap();
    assert!(broker.0.lock().unwrap().deliveries.is_empty());
    broker.0.lock().unwrap().plain_error = Some(PublishErrorKind::MaxPayloadExceeded);
    let error = Target::send_from_store(&target, key.clone()).unwrap_err();
    assert_eq!(
        error.downcast_ref::<PublishError>().unwrap().kind(),
        PublishErrorKind::MaxPayloadExceeded
    );
    assert_eq!(queue.list_all(), [key.clone()]);

    Target::send_from_store(&target, key.clone()).unwrap();
    Target::send_from_store(&target, key).unwrap();

    assert_eq!(queue.length(), 0);
    assert_eq!(broker.0.lock().unwrap().deliveries.len(), 1);
}

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "s3lite-notify-nats-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn connected_target(args: NATSArgs) -> (NATSTarget, Broker) {
    let broker = Broker::default();
    let dialed: Connection = Arc::new(broker.clone());
    let mut target = NATSTarget::new("archive", args, silent_logger(), None);
    target.dial = Arc::new(move |_, _| Ok(dialed.clone()));
    (target, broker)
}

fn assert_not_connected(error: anyhow::Error) {
    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}

fn silent_logger() -> crate::internal::logger::LogOnce {
    Arc::new(|_, _, _, _| {})
}

fn jetstream_args() -> NATSArgs {
    let mut args = args();
    args.jet_stream.enable = true;
    args
}

fn args() -> NATSArgs {
    NATSArgs {
        enable: true,
        address: parse_host("broker.example:4222").unwrap(),
        subject: "objects.created".into(),
        ..Default::default()
    }
}

fn created_event() -> event::Event {
    let mut event = event::Event {
        event_name: event::parse_name("s3:ObjectCreated:Put").unwrap(),
        ..Default::default()
    };
    event.s3.bucket.name = "archive".into();
    event.s3.object.key = "daily/report".into();

    event
}

#[test]
fn a_closed_nats_target_refuses_to_dial_a_connection() {
    let mut target = NATSTarget::new("archive", args(), Arc::new(|_, _, _, _| {}), None);
    let attempts = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&attempts);
    target.dial = Arc::new(move |_, _| {
        seen.fetch_add(1, Ordering::SeqCst);
        Err(io::Error::from(io::ErrorKind::ConnectionRefused).into())
    });
    target.quit_ch.cancel();

    let error = target.init_nats().unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
    assert_eq!(attempts.load(Ordering::SeqCst), 0, "a closed target must not open a connection");
}

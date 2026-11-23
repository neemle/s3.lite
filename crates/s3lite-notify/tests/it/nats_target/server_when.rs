use s3lite_kernel::domain::kernel::net as xnet;
use crate::common::{TempDir, clean, dead_addr, ev, install_crypto_provider, is_not_connected, wait_for};
use parking_lot::Mutex;
use s3lite_notify::internal::event::target;
use s3lite_notify::internal::event::target::{NATSArgs, NATSTarget};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use crate::nats_target::nats::Nats;
use crate::nats_target::an_error::{args_for, recording_logger, target_for};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failure_other_than_no_server_is_logged_when_the_target_starts() {
    let _e = clean();
    let nats = Nats::start();
    let (logger, lines) = recording_logger();
    let mut broken = args_for(&nats.address);
    broken.user_credentials = "/nonexistent/user.creds".to_string();
    let target = target::new_nats_target("2", broken, logger).unwrap();
    assert!(target.is_active().is_err());
    assert_eq!(lines.lock().len(), 1, "{:?}", lines.lock());
    let (logger, lines) = recording_logger();
    let target = target::new_nats_target("3", args_for(&dead_addr()), logger).unwrap();
    assert!(target.is_active().is_err());
    assert!(lines.lock().is_empty(), "no server is the normal offline case: {:?}", lines.lock());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn half_a_login_or_half_a_client_certificate_is_not_sent() {
    let _e = clean();
    let nats = Nats::start();
    let half_login = target_for(&nats.address, |args| args.username = "events".to_string());
    assert!(half_login.is_active().unwrap());
    let half_certificate = target_for(&nats.address, |args| args.client_cert = "/nonexistent/client.crt".to_string());
    assert!(half_certificate.is_active().unwrap());
    wait_for("both connects", || nats.connects.lock().len() == 2);
    assert!(nats.connects.lock().iter().all(|connect| connect["user"].is_null() && connect["pass"].is_null()));
}

#[test]
fn the_pairs_of_the_arguments_must_be_complete() {
    let base = NATSArgs { enable: true, address: xnet::parse_host("nats.test:4222").unwrap(), subject: "s".into(), ..Default::default() };
    let rejected = |args: NATSArgs| args.ensure_valid().is_err();
    assert!(rejected(NATSArgs { client_cert: "c".into(), ..base.clone() }));
    assert!(rejected(NATSArgs { client_key: "k".into(), ..base.clone() }));
    assert!(!rejected(NATSArgs { client_cert: "c".into(), client_key: "k".into(), ..base.clone() }));
    assert!(rejected(NATSArgs { username: "u".into(), ..base.clone() }));
    assert!(rejected(NATSArgs { password: "p".into(), ..base.clone() }));
    assert!(!rejected(NATSArgs { username: "u".into(), password: "p".into(), ..base.clone() }));
    assert!(!rejected(NATSArgs { queue_dir: "/absolute/queue".into(), ..base.clone() }));
    assert!(rejected(NATSArgs { queue_dir: "relative".into(), ..base }));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_full_queue_refuses_the_next_event_and_an_offline_server_keeps_the_stored_ones() {
    let _e = clean();
    let directory = TempDir::new("nats-full");
    let target = target_for(&dead_addr(), |args| {
        args.queue_dir = directory.path();
        args.queue_limit = 1;
    });
    // no replay may run in the background: the test drives the replay of the stored event itself
    target.quit_ch.cancel();
    target.save(ev("b", "one")).unwrap();
    assert!(target.save(ev("b", "two")).unwrap_err().to_string().contains("limit"));
    let key = target.store().unwrap().list_all().pop().unwrap();
    assert!(target.send_from_store(key).is_err());
    assert_eq!(target.store().unwrap().length(), 1, "an event that could not be sent stays queued");
    target.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_credentials_file_is_read_when_the_target_connects() {
    let _e = clean();
    let nats = Nats::start();
    let directory = TempDir::new("nats-creds");
    let seed = nkeys::KeyPair::new_user().seed().unwrap();
    let credentials = format!("-----BEGIN NATS USER JWT-----\neyJ0eXAiOiJKV1QifQ.e30.c2ln\n------END NATS USER JWT------\n\n-----BEGIN USER NKEY SEED-----\n{seed}\n------END USER NKEY SEED------\n");
    let path = directory.0.join("user.creds");
    std::fs::write(&path, credentials).unwrap();
    let target = target_for(&nats.address, |args| args.user_credentials = path.to_string_lossy().to_string());
    assert!(target.is_active().unwrap());
    wait_for("the connect", || !nats.connects.lock().is_empty());
    assert!(nats.connects.lock()[0]["jwt"].as_str().is_some_and(|jwt| jwt.starts_with("eyJ")), "{:?}", nats.connects.lock()[0]);
    target.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_target_that_never_connected_dials_when_it_is_checked_and_a_missing_server_is_not_connected() {
    let _e = clean();
    let nats = Nats::start();
    target_for(&nats.address, |_| {}).check_active().unwrap();
    wait_for("the connect", || !nats.connects.lock().is_empty());
    let error = target_for(&dead_addr(), |_| {}).check_active().unwrap_err();
    assert!(is_not_connected(&error), "{error}");
}

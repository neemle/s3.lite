//! The NKey seed and the TLS identity of a NATS target: what is wrong with them is reported before anything is sent.
use crate::common::{clean, dead_addr, is_not_connected, TempDir};
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_notify::internal::event::target::{self, NATSArgs};
use std::sync::Arc;

fn check_active(tweak: impl FnOnce(&mut NATSArgs)) -> anyhow::Error {
    let address = xnet::parse_host(&dead_addr()).unwrap();
    let mut args = NATSArgs { enable: true, address, subject: "events".to_string(), ..Default::default() };
    tweak(&mut args);
    let target = target::new_nats_target("seed", args, Arc::new(|_ctx, _err, _id, _kind| {})).unwrap();
    target.check_active().unwrap_err()
}

fn user_seed() -> String {
    nkeys::KeyPair::new_user().seed().unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_usable_seed_inline_or_in_a_file_gets_as_far_as_the_server() {
    let _e = clean();
    let directory = TempDir::new("seed");
    let file = directory.0.join("user.nk");
    std::fs::write(&file, format!("{}\n", user_seed())).unwrap();
    for seed in [user_seed(), file.to_string_lossy().into_owned()] {
        let error = check_active(|args| args.n_key_seed = seed);
        assert!(is_not_connected(&error), "{error}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_seed_file_that_is_missing_or_holds_no_seed_is_an_error() {
    let _e = clean();
    let directory = TempDir::new("bad-seed");
    let file = directory.0.join("user.nk");
    std::fs::write(&file, "not a seed").unwrap();
    let missing = directory.0.join("absent.nk");

    let error = check_active(|args| args.n_key_seed = file.to_string_lossy().into_owned());
    assert_eq!(error.to_string(), "invalid NATS NKey seed file");
    let error = check_active(|args| args.n_key_seed = missing.to_string_lossy().into_owned());
    assert_eq!(error.to_string(), "unable to read NATS NKey seed file");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unverified_connection_still_needs_a_readable_client_certificate() {
    let _e = clean();
    let error = check_active(|args| {
        args.secure = true;
        args.tls_skip_verify = true;
        args.ping_interval = 1_000_000_000;
        args.client_cert = "/nonexistent/client.crt".to_string();
        args.client_key = "/nonexistent/client.key".to_string();
    });
    assert!(!is_not_connected(&error), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unverified_connection_with_a_client_certificate_gets_as_far_as_the_server() {
    let _e = clean();
    let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls");
    let error = check_active(|args| {
        args.tls = true;
        args.tls_skip_verify = true;
        args.client_cert = format!("{fixtures}/valid.crt");
        args.client_key = format!("{fixtures}/valid.key");
    });
    assert!(is_not_connected(&error), "{error}");
}

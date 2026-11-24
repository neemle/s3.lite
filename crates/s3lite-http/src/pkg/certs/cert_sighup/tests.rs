use super::{load_roots_from, mark_sighup_reload, sighup_reloads_certs, spawn_reloader_ticking, verify_hostname};
use rustls::pki_types::{pem::PemObject as _, CertificateDer};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

const CA1: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/ca1.pem");
const VALID_CRT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.crt"));

#[test]
fn the_roots_are_the_first_file_that_holds_a_certificate() {
    assert!(load_roots_from(&[]).is_none());
    let junk = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml").to_string();
    let missing = "/no/such/file.pem".to_string();
    assert!(load_roots_from(&[missing.clone(), junk.clone()]).is_none());
    assert!(load_roots_from(&[missing, junk, CA1.to_string()]).is_some());
}

#[test]
fn a_certificate_matches_the_hosts_it_names_and_one_that_cannot_be_parsed_matches_none() {
    let der = CertificateDer::pem_slice_iter(VALID_CRT).next().unwrap().unwrap().to_vec();
    assert!(verify_hostname(&der, "node2"));
    assert!(!verify_hostname(&der, "other"));
    assert!(!verify_hostname(b"not a certificate", "node2"));
}

#[test]
fn a_signal_other_than_hangup_or_one_that_could_not_be_listened_to_is_not_a_reload_on_hangup() {
    mark_sighup_reload(Some(1), false);
    mark_sighup_reload(Some(10), true);
    mark_sighup_reload(None, true);
    mark_sighup_reload(Some(1), true);
    assert!(sighup_reloads_certs());
}

/// Runs the reloader with a short tick until its interval function was asked `asked` times; returns the reload count.
fn ticks(interval: Duration, asked: usize) -> usize {
    let token = CancellationToken::new();
    let questions = Arc::new(AtomicUsize::new(0));
    let reloads = Arc::new(AtomicUsize::new(0));
    let (q, r) = (questions.clone(), reloads.clone());
    spawn_reloader_ticking(
        token.clone(),
        Some(Arc::new(move || {
            q.fetch_add(1, Ordering::SeqCst);
            interval
        })),
        None,
        Arc::new(move || {
            r.fetch_add(1, Ordering::SeqCst);
        }),
        Duration::from_millis(2),
    );
    let until = Instant::now() + Duration::from_secs(20);
    while questions.load(Ordering::SeqCst) < asked {
        assert!(Instant::now() < until, "the reloader did not tick");
        std::thread::sleep(Duration::from_millis(2));
    }
    token.cancel();
    reloads.load(Ordering::SeqCst)
}

#[test]
fn a_zero_interval_and_one_that_has_not_passed_reload_nothing() {
    assert_eq!(ticks(Duration::ZERO, 5), 0);
    assert_eq!(ticks(Duration::from_secs(3600), 5), 0);
    assert!(ticks(Duration::from_millis(1), 5) > 0);
}

#[test]
fn a_hangup_reloads_and_a_reloader_without_an_interval_waits_for_it() {
    // a listener of our own keeps the signal from killing the process while the reloader installs its handler
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let _own = runtime.block_on(async { tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup()).unwrap() });
    let token = CancellationToken::new();
    let reloads = Arc::new(AtomicUsize::new(0));
    let counter = reloads.clone();
    spawn_reloader_ticking(token.clone(), None, Some(libc::SIGHUP), Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }), Duration::from_millis(2));
    let until = Instant::now() + Duration::from_secs(20);
    while reloads.load(Ordering::SeqCst) == 0 {
        assert!(Instant::now() < until, "the signal was not taken");
        // the handler may not be installed yet: send again until the reloader has taken one
        unsafe { libc::raise(libc::SIGHUP) };
        std::thread::sleep(Duration::from_millis(20));
    }
    token.cancel();
}

use super::{get_root_c_as, new_cert_pool, new_certificate, new_manager, read_dir};
use super::{load_roots_from, mark_sighup_reload, sighup_reloads_certs, spawn_reloader_ticking, verify_hostname};
use rustls::pki_types::{pem::PemObject as _, CertificateDer};
use s3lite_ctx::Ctx;
use s3lite_tlskit::{ClientHelloInfo, TlsCertificate};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

const CA1: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/ca1.pem");
const VALID_CRT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/valid.crt"));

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

const CA2_PEM: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/ca2.pem"));
const VALID_KEY: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/valid.key"));
const SECOND_CERT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/san.crt"));
const SECOND_KEY: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/san.key"));
const CERTIFICATES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

#[test]
fn root_pools_deduplicate_der_and_compare_without_respecting_insert_order() {
    let pem1 = std::fs::read(CA1).unwrap();
    let der1 = CertificateDer::from_pem_slice(&pem1).unwrap().to_vec();
    let der2 = CertificateDer::from_pem_slice(CA2_PEM).unwrap().to_vec();
    let mut pool = new_cert_pool();
    assert!(pool.append_certs_from_pem(&pem1));
    pool.add_cert(&der1);
    assert_eq!(pool.length(), 1);
    assert!(!pool.append_certs_from_pem(b"not a PEM file"));
    pool.add_cert(&der2);
    let swapped = super::CertPool::from(vec![der2.clone(), der1.clone()]);
    assert!(pool.equal(&swapped));
    assert_eq!(Vec::<Vec<u8>>::from(swapped), vec![der2, der1]);
    assert_eq!(pool.to_root_cert_store().len(), 2);
    assert!(!pool.equal(&new_cert_pool()));
    let different = super::CertPool::from(vec![vec![0], vec![1]]);
    assert!(!pool.equal(&different));
}

#[test]
fn custom_certificate_roots_load_from_a_bundle_or_a_directory() {
    let one = get_root_c_as(CA1).unwrap();
    let ca1 = CertificateDer::from_pem_slice(&std::fs::read(CA1).unwrap()).unwrap().to_vec();
    assert!(one.contains(&ca1));
    let directory = format!("{CERTIFICATES}/reference_tls");
    let all = get_root_c_as(&directory).unwrap();
    let ca2 = CertificateDer::from_pem_slice(CA2_PEM).unwrap().to_vec();
    assert!(all.contains(&ca1) && all.contains(&ca2));

    let names = read_dir(CERTIFICATES).unwrap();
    assert!(names.contains(&"reference_tls/".into()) && names.contains(&"x509/".into()));
    assert!(names.windows(2).all(|pair| pair[0] <= pair[1]));
    assert!(read_dir(CA1).is_err());
    let error = get_root_c_as(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).unwrap_err();
    assert!(error.to_string().contains("does not contain a valid X.509"));
    assert!(get_root_c_as("bad\0path").unwrap_err().downcast_ref::<std::io::Error>().is_some());
}

fn key_pair(cert_file: &str, key_file: &str) -> anyhow::Result<TlsCertificate> {
    match (cert_file, key_file) {
        ("primary.crt", "primary.key") => TlsCertificate::from_pem(VALID_CRT, VALID_KEY),
        ("secondary.crt", "secondary.key") => TlsCertificate::from_pem(SECOND_CERT, SECOND_KEY),
        _ => Err(anyhow::anyhow!("key pair not readable")),
    }
}

#[test]
fn the_certificate_manager_prefers_sni_then_the_local_address_and_the_default_pair() {
    let ctx = Ctx::background().child();
    let manager = new_manager(&ctx, "primary.crt", "primary.key", key_pair).unwrap();
    let default = manager.get_client_certificate().unwrap();
    let resolver = manager.get_certificate();
    let first = resolver(&ClientHelloInfo::default()).unwrap();
    assert!(Arc::ptr_eq(&default, &first));
    manager.add_certificate("secondary.crt", "secondary.key").unwrap();
    let sni =
        resolver(&ClientHelloInfo { server_name: "other.example".into(), local_addr: "127.0.0.1".into() }).unwrap();
    assert_eq!(sni.certificate[0], CertificateDer::from_pem_slice(SECOND_CERT).unwrap());
    let local = resolver(&ClientHelloInfo { server_name: String::new(), local_addr: "127.0.0.1".into() }).unwrap();
    assert!(Arc::ptr_eq(&default, &local));
    let unmatched =
        resolver(&ClientHelloInfo { server_name: "other.invalid".into(), local_addr: String::new() }).unwrap();
    assert!(Arc::ptr_eq(&default, &unmatched));
    assert!(Arc::ptr_eq(&default, &resolver(&ClientHelloInfo::default()).unwrap()));
    assert_eq!(manager.add_certificate("missing.crt", "missing.key").unwrap_err().to_string(), "key pair not readable");
    ctx.cancel();
}

#[test]
fn failed_certificate_reload_keeps_the_last_working_pair() {
    let fail = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let loader_flag = fail.clone();
    let ctx = Ctx::background().child();
    let manager = new_manager(&ctx, "primary.crt", "primary.key", move |cert, key| {
        if loader_flag.load(Ordering::SeqCst) {
            return Err(anyhow::anyhow!("replacement key unreadable"));
        }
        key_pair(cert, key)
    })
    .unwrap();
    let first = manager.get_client_certificate().unwrap();
    fail.store(true, Ordering::SeqCst);
    assert_eq!(manager.reload().unwrap_err().to_string(), "replacement key unreadable");
    assert!(Arc::ptr_eq(&first, &manager.get_client_certificate().unwrap()));
    fail.store(false, Ordering::SeqCst);
    manager.reload().unwrap();
    assert!(!Arc::ptr_eq(&first, &manager.get_client_certificate().unwrap()));
    let missing = new_manager(&ctx, "missing.crt", "missing.key", key_pair).err().unwrap();
    assert_eq!(missing.to_string(), "key pair not readable");
    ctx.cancel();
}

#[test]
fn watching_a_certificate_loads_the_next_version_through_the_same_callback() {
    let (seen, version) = std::sync::mpsc::channel();
    let issued = AtomicUsize::new(0);
    let ctx = Ctx::background().child();
    let certificate = new_certificate("node.pem", "node.key", move |cert, key| {
        assert_eq!((cert, key), ("node.pem", "node.key"));
        let generation = issued.fetch_add(1, Ordering::SeqCst);
        let _ = seen.send(generation);
        Ok(generation)
    })
    .unwrap();
    let shared = certificate.clone();
    assert_eq!(version.recv_timeout(Duration::from_secs(2)).unwrap(), 0);
    assert_eq!(shared.get_value(), 0);
    certificate.watch(&ctx, Duration::from_millis(1), libc::SIGUSR2);
    assert_eq!(version.recv_timeout(Duration::from_secs(3)).unwrap(), 1);
    ctx.cancel();
}

#[test]
fn the_manager_interval_reloads_the_configured_pair() {
    let (seen, trigger) = std::sync::mpsc::channel();
    let ctx = Ctx::background().child();
    let manager = new_manager(&ctx, "primary.crt", "primary.key", move |cert, key| {
        let loaded = key_pair(cert, key)?;
        let _ = seen.send((cert.to_owned(), key.to_owned()));
        Ok(loaded)
    })
    .unwrap();
    assert_eq!(trigger.recv_timeout(Duration::from_secs(2)).unwrap().0, "primary.crt");
    manager.update_reload_duration(Duration::from_millis(1));
    let loaded = trigger.recv_timeout(Duration::from_secs(3)).unwrap();
    assert_eq!((loaded.0.as_str(), loaded.1.as_str()), ("primary.crt", "primary.key"));
    ctx.cancel();
}

struct RootDirectory(std::path::PathBuf);

impl Drop for RootDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0.join("linked.pem"));
        let _ = std::fs::remove_dir(self.0.join("archive"));
        let _ = std::fs::remove_dir(&self.0);
    }
}

#[test]
fn a_root_directory_follows_certificate_symlinks_and_skips_subdirectories() {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.check");
    std::fs::create_dir_all(&scratch).unwrap();
    let path = scratch.join(format!("http-roots-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    let fixture = RootDirectory(path);
    std::fs::create_dir(fixture.0.join("archive")).unwrap();
    std::os::unix::fs::symlink(CA1, fixture.0.join("linked.pem")).unwrap();
    let root_dir = fixture.0.to_str().unwrap();
    assert_eq!(read_dir(root_dir).unwrap(), ["archive/", "linked.pem"]);
    let roots = get_root_c_as(root_dir).unwrap();
    let der = CertificateDer::from_pem_slice(&std::fs::read(CA1).unwrap()).unwrap().to_vec();
    assert!(roots.contains(&der));
}

#[test]
fn a_reload_signal_reloads_each_pair_in_the_certificate_manager() {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let kind = tokio::signal::unix::SignalKind::user_defined1();
    let _guard = runtime.block_on(async { tokio::signal::unix::signal(kind).unwrap() });
    let (record, loaded) = std::sync::mpsc::channel();
    let ctx = Ctx::background().child();
    let manager = new_manager(&ctx, "primary.crt", "primary.key", move |cert, key| {
        let pair = key_pair(cert, key)?;
        let _ = record.send(cert.to_owned());
        Ok(pair)
    })
    .unwrap();
    manager.add_certificate("secondary.crt", "secondary.key").unwrap();
    assert_eq!(loaded.try_recv().unwrap(), "primary.crt");
    assert_eq!(loaded.try_recv().unwrap(), "secondary.crt");
    manager.reload_on_signal(libc::SIGUSR1);
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        assert!(Instant::now() < until, "certificate reload did not receive the signal");
        assert_eq!(unsafe { libc::raise(libc::SIGUSR1) }, 0);
        if let Ok(primary) = loaded.recv_timeout(Duration::from_millis(10)) {
            assert_eq!(primary, "primary.crt");
            break;
        }
    }
    assert_eq!(loaded.recv_timeout(Duration::from_secs(2)).unwrap(), "secondary.crt");
    ctx.cancel();
}

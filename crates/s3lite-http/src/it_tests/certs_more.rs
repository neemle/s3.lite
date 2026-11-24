//! The certificate pool and the root CAs at their edges, and a certificate that watches its files.
use rustls::pki_types::{pem::PemObject as _, CertificateDer};
use s3lite_ctx::Ctx;
use crate::pkg::certs;
use std::time::{Duration, Instant};

const CA1: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/ca1.pem"));
const CA2: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/ca2.pem"));

fn der(pem: &[u8]) -> Vec<u8> {
    CertificateDer::pem_slice_iter(pem).next().unwrap().unwrap().to_vec()
}

#[test]
fn a_pool_keeps_each_certificate_once_and_converts_to_and_from_lists() {
    let mut pool = certs::new_cert_pool();
    pool.add_cert(der(CA1));
    pool.add_cert(der(CA1));
    pool.add_cert(der(CA2));
    assert_eq!(pool.len(), 2, "a duplicate is ignored");
    let list: Vec<Vec<u8>> = pool.into();
    assert_eq!(list.len(), 2);
    let again = certs::CertPool::from(list);
    assert_eq!(again.length(), 2);
    assert_eq!(again.to_root_cert_store().len(), 2);
}

struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let path = std::env::temp_dir().join(format!("s3lite-http-more-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Scratch(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn root_cas_from_a_directory_skip_what_cannot_be_read_and_a_bad_path_is_an_error() {
    let scratch = Scratch::new("roots");
    std::fs::write(scratch.0.join("one.pem"), CA1).unwrap();
    std::fs::write(scratch.0.join("junk.txt"), b"not a certificate").unwrap();
    std::fs::create_dir_all(scratch.0.join("nested")).unwrap();
    std::os::unix::fs::symlink(scratch.0.join("nested"), scratch.0.join("link-to-a-directory")).unwrap();
    std::os::unix::fs::symlink(scratch.0.join("missing"), scratch.0.join("dangling")).unwrap();
    let pool = certs::get_root_c_as(&scratch.0.to_string_lossy()).expect("the readable certificate is enough");
    assert!(pool.iter().any(|certificate| *certificate == der(CA1)));
    let bad = certs::get_root_c_as("a\0b");
    assert!(bad.is_err(), "a path that cannot be a path is an error, not a missing directory");
    let junk = scratch.0.join("junk.txt");
    assert!(certs::get_root_c_as(&junk.to_string_lossy()).is_err(), "a file without a certificate is refused");
}

#[tokio::test]
async fn a_certificate_that_watches_its_files_picks_up_a_replacement_and_a_clone_shares_it() {
    let scratch = Scratch::new("watch");
    let (crt, key) = (scratch.0.join("c.pem"), scratch.0.join("k.pem"));
    std::fs::write(&crt, b"v1").unwrap();
    std::fs::write(&key, b"k").unwrap();
    let certificate = certs::new_certificate(&crt.to_string_lossy(), &key.to_string_lossy(), |crt: &str, _key: &str| Ok(std::fs::read_to_string(crt)?)).unwrap();
    let twin = certificate.clone();
    let ctx = Ctx::background().child();
    certificate.watch(&ctx, Duration::from_millis(100), 10); // SIGUSR1: nothing sends it
    std::fs::write(&crt, b"v2").unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while *twin.get_arc() != "v2" {
        assert!(Instant::now() < until, "the periodic reload never happened");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    ctx.cancel();
    let _ = certs::sighup_reloads_certs();
}

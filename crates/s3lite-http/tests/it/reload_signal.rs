//! `SIGHUP` reloads the certificates of a manager that asked for it. A signal reaches the whole process, so the case runs
//! in a process of its own.
use rustls::pki_types::{pem::PemObject as _, CertificateDer};
use s3lite_config::internal::config::load_x509_key_pair;
use s3lite_ctx::Ctx;
use s3lite_http::pkg::certs::{self, ClientHelloInfo};
use std::time::{Duration, Instant};

const CHILD: &str = "S3LITE_HTTP_TEST_SIGHUP_CHILD";

fn wait_for(what: &str, condition: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !condition() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn reload_on_the_signal() {
    let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls");
    let directory = std::env::temp_dir().join(format!("s3lite-http-sighup-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let (certificate, key) = (directory.join("public.crt"), directory.join("private.key"));
    let install = |name: &str| {
        std::fs::copy(format!("{fixtures}/{name}.crt"), &certificate).unwrap();
        std::fs::copy(format!("{fixtures}/{name}.key"), &key).unwrap();
    };
    install("valid");
    let manager = certs::new_manager(&Ctx::background(), &certificate.to_string_lossy(), &key.to_string_lossy(), load_x509_key_pair).unwrap();
    manager.reload_on_signal(certs::SIGHUP);
    wait_for("the signal listener", certs::sighup_reloads_certs);

    install("san");
    // SAFETY: the listener for the signal is installed, so it does not end the process.
    assert_eq!(unsafe { libc::raise(libc::SIGHUP) }, 0);
    let wanted = CertificateDer::from_pem_file(format!("{fixtures}/san.crt")).unwrap();
    let hello = ClientHelloInfo { server_name: String::new(), local_addr: String::new() };
    wait_for("the reload", || (manager.get_certificate())(&hello).unwrap().certificate[0] == wanted);
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn a_hangup_signal_reloads_the_certificates() {
    if std::env::var_os(CHILD).is_some() {
        reload_on_the_signal();
        return;
    }
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .env(CHILD, "1")
        .args(["--exact", "reload_signal::a_hangup_signal_reloads_the_certificates", "--test-threads=1"])
        .output()
        .unwrap();
    let output = String::from_utf8_lossy(&result.stdout);
    assert!(result.status.success() && output.contains("1 passed"), "{output}");
}

#[tokio::test]
async fn a_signal_other_than_hangup_leaves_hangup_reload_off() {
    let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls");
    let (certificate, key) = (format!("{fixtures}/valid.crt"), format!("{fixtures}/valid.key"));
    let manager = certs::new_manager(&Ctx::background(), &certificate, &key, load_x509_key_pair).unwrap();
    manager.reload_on_signal(libc::SIGUSR2);
    manager.update_reload_duration(Duration::ZERO);
    // an interval of zero is "never": several looks of the reloader pass and nothing changes or stops
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let hello = ClientHelloInfo { server_name: String::new(), local_addr: String::new() };
    let wanted = CertificateDer::from_pem_file(&certificate).unwrap();
    assert_eq!((manager.get_certificate())(&hello).unwrap().certificate[0], wanted);
    assert!(!certs::sighup_reloads_certs());
}

use crate::common::{clean, ev, wait_for};
use s3lite_bucket_rules::internal::event::{Event, STORE_EXTENSION};
use s3lite_logger::internal::store;
use s3lite_logger::internal::store::Store;
use s3lite_config::internal::config;
use s3lite_notify::internal::config::notify;
use s3lite_notify::internal::event::target::{WebhookTarget, new_webhook_target};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use crate::webhook_target::target_an::{args, quiet, target_for};
use crate::webhook_target::constants::{CERTIFICATE_AUTHORITY, CLIENT_CERTIFICATE, CLIENT_KEY};

pub(super) fn target_with_store_and_limit(url: &str, queue_dir: &str, limit: u64) -> Arc<WebhookTarget> {
    let store = store::new_queue_store::<Event>(queue_dir, limit, STORE_EXTENSION);
    store.open().unwrap();
    let mut target = new_webhook_target(CancellationToken::new(), "1", args(url), quiet(), None).unwrap();
    Arc::get_mut(&mut target).unwrap().store = Some(Arc::new(store));
    target
}

/// An HTTPS server that asks for a client certificate and records the one it is given; it trusts the authority that issued the
/// test certificate, which is also its own.
fn https_server(presented: Arc<parking_lot::Mutex<Vec<Vec<u8>>>>) -> u16 {
    use rustls::pki_types::{pem::PemObject as _, CertificateDer, PrivateKeyDer};
    use std::io::{Read, Write};
    let certificate_pem = std::fs::read(CLIENT_CERTIFICATE).unwrap();
    let certificates: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(&certificate_pem).map(Result::unwrap).collect();
    let key = PrivateKeyDer::from_pem_slice(&std::fs::read(CLIENT_KEY).unwrap()).unwrap();
    let mut roots = rustls::RootCertStore::empty();
    for authority in CertificateDer::pem_slice_iter(&std::fs::read(CERTIFICATE_AUTHORITY).unwrap()) {
        roots.add(authority.unwrap()).unwrap();
    }
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier = rustls::server::WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider.clone()).allow_unauthenticated().build().unwrap();
    let config = Arc::new(rustls::ServerConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap().with_client_cert_verifier(verifier).with_single_cert(certificates, key).unwrap());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut tcp in listener.incoming().flatten() {
            let mut connection = rustls::ServerConnection::new(config.clone()).unwrap();
            let mut tls = rustls::Stream::new(&mut connection, &mut tcp);
            let mut head = Vec::new();
            let mut byte = [0_u8; 1];
            while !head.ends_with(b"\r\n\r\n") {
                if tls.read_exact(&mut byte).is_err() {
                    break;
                }
                head.push(byte[0]);
            }
            let length = String::from_utf8_lossy(&head).to_lowercase().lines().find_map(|line| line.strip_prefix("content-length:").map(|value| value.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
            let mut body = vec![0_u8; length];
            let _ = tls.read_exact(&mut body);
            let _ = tls.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
            let _ = tls.flush();
            if let Some(chain) = connection.peer_certificates() {
                presented.lock().extend(chain.iter().map(|certificate| certificate.as_ref().to_vec()));
            }
        }
    });
    port
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_client_certificate_is_offered_to_an_https_endpoint_that_asks_for_one() {
    let mut e = clean();
    e.set("SSL_CERT_FILE", CERTIFICATE_AUTHORITY);
    crate::common::install_crypto_provider();
    let presented = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let port = https_server(presented.clone());
    let webhook_target = target_for(&format!("https://localhost:{port}/hook"), |item| {
        item.client_cert = CLIENT_CERTIFICATE.to_string();
        item.client_key = CLIENT_KEY.to_string();
    });
    assert!(webhook_target.is_active().unwrap());
    webhook_target.send(ev("b", "k")).unwrap_or_else(|error| panic!("{error:#}"));
    let certificate_pem = std::fs::read(CLIENT_CERTIFICATE).unwrap();
    use rustls::pki_types::{pem::PemObject as _, CertificateDer};
    let expected = CertificateDer::pem_slice_iter(&certificate_pem).next().unwrap().unwrap();
    wait_for("the server to record the certificate", || !presented.lock().is_empty());
    assert_eq!(presented.lock()[0], expected.as_ref());
}

fn private_authority() -> rustls::RootCertStore {
    use rustls::pki_types::{pem::PemObject as _, CertificateDer};
    let mut roots = rustls::RootCertStore::empty();
    for authority in CertificateDer::pem_slice_iter(&std::fs::read(CERTIFICATE_AUTHORITY).unwrap()) {
        roots.add(authority.unwrap()).unwrap();
    }
    roots
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_endpoint_of_a_private_authority_is_trusted_by_a_target_with_a_client_certificate() {
    let _e = clean();
    crate::common::install_crypto_provider();
    let presented = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let port = https_server(presented.clone());
    let mut kvs = notify::DEFAULT_NOTIFICATION_KVS["notify_webhook"].clone();
    let endpoint = format!("https://localhost:{port}/hook");
    for (key, value) in [("enable", "on"), ("endpoint", &endpoint), ("client_cert", CLIENT_CERTIFICATE), ("client_key", CLIENT_KEY)] {
        kvs.set(key, value);
    }
    let mut server_config = config::Config::default();
    server_config.insert("notify_webhook".to_string(), [("private".to_string(), kvs)].into());
    let tls = s3lite_http::internal::http::TlsConfig { root_c_as: Some(private_authority()), ..Default::default() };
    let transport = notify::NotifyTransport { client: None, tls };

    let targets = notify::fetch_enabled_targets(&CancellationToken::new(), &server_config, transport).await.unwrap();
    let target = targets.targets.read().values().next().unwrap().clone();
    assert!(target.is_active().unwrap());
    target.save(ev("b", "k")).unwrap_or_else(|error| panic!("{error:#}"));

    wait_for("the server to record the certificate", || !presented.lock().is_empty());
}

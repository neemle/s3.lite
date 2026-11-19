//! The scripted S3 endpoint of the client tests (`s3lite_testkit::scripted_http`), plus the https variant that needs the test
//! certificate of this crate.
use tokio_rustls::rustls::pki_types::{pem::PemObject as _, CertificateDer, PrivateKeyDer};
use std::sync::{Arc, Mutex};
pub use s3lite_testkit::scripted_http::*;
use tokio::net::TcpListener;

/// An https endpoint with the test certificate (`tests/fixtures/leaf.crt` and `leaf.p8` (a throw-away test key), signed by `ca.crt`).
pub async fn start_tls(handler: impl Fn(&Req) -> Resp + Send + Sync + 'static) -> Fake {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let certs: Vec<_> = CertificateDer::pem_file_iter(fixtures.join("leaf.crt")).unwrap().collect::<Result<_, _>>().unwrap();
    let key = PrivateKeyDer::from_pem_file(fixtures.join("leaf.p8")).unwrap();
    // rustls cannot choose a process level provider when both backends are linked (the server installs aws-lc-rs at startup)
    let _ = tokio_rustls::rustls::crypto::aws_lc_rs::default_provider().install_default();
    let config = tokio_rustls::rustls::ServerConfig::builder().with_no_client_auth().with_single_cert(certs, key).unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("addr");
    let log: RequestLog = Arc::new(Mutex::new(Vec::new()));
    let handler: Arc<Handler> = Arc::new(handler);
    let served_log = log.clone();
    let task = tokio::spawn(async move {
        loop {
            let Ok((connection, _)) = listener.accept().await else { return };
            let (handler, served_log, acceptor) = (handler.clone(), served_log.clone(), acceptor.clone());
            tokio::spawn(accept_tls(acceptor, connection, handler, served_log));
        }
    });
    Fake::from_parts(address, log, task)
}

/// Completes the TLS handshake of one accepted connection and serves it.
async fn accept_tls(acceptor: tokio_rustls::TlsAcceptor, connection: tokio::net::TcpStream, handler: Arc<Handler>, served_log: RequestLog) {
    if let Ok(tls) = acceptor.accept(connection).await {
        let _ = serve(tls, handler, served_log).await;
    }
}

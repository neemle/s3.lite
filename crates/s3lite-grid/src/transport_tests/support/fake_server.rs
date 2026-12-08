use crate::internal::grid::*;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use crate::transport_tests::support::constants::TIMEOUT;
use crate::transport_tests::support::read_frame::{install_crypto_provider, options, read_head, should_connect};
use crate::transport_tests::support::wire::Wire;
use crate::transport_tests::support::fake_connection::FakeConnection;

// A websocket server that a manager dials: it accepts the upgrade, reads the connect message and answers as the test says.
pub struct FakeServer {
    pub listener: TcpListener,
    pub host: String,
    tls: Option<Arc<rustls::ServerConfig>>,
}

impl FakeServer {
pub async fn start() -> FakeServer {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        FakeServer { listener, host, tls: None }
    }

// A server that speaks TLS with the certificate of the fixtures (valid for 127.0.0.1); the host is an https one.
    pub async fn start_tls() -> FakeServer {
        install_crypto_provider();
        use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
        let certificates: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/valid.crt"))).map(Result::unwrap).collect();
        let key = PrivateKeyDer::from_pem_slice(include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/valid.key"))).unwrap();
        let config = rustls::ServerConfig::builder().with_no_client_auth().with_single_cert(certificates, key).unwrap();
        let mut server = FakeServer::start().await;
        server.host = server.host.replacen("http://", "https://", 1);
        server.tls = Some(Arc::new(config));
        server
    }

// The client side of the TLS fixtures: trusts the CA that signed the server certificate.
    pub fn trusting_client_config() -> Arc<rustls::ClientConfig> {
        install_crypto_provider();
        use rustls::pki_types::{pem::PemObject, CertificateDer};
        let mut roots = rustls::RootCertStore::empty();
        for certificate in CertificateDer::pem_slice_iter(include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/ca1.pem"))) {
            roots.add(certificate.unwrap()).unwrap();
        }
        Arc::new(rustls::ClientConfig::builder().with_root_certificates(roots).with_no_client_auth())
    }

// A manager that dials this server; its connection to it starts at once.
    pub fn manager_dialing(&self, tweak: impl FnOnce(&mut ManagerOptions)) -> Arc<Manager> {
        self.manager_dialing_in(Ctx::background(), tweak)
    }

// The same, with the context the manager (and so its dials) lives in.
    pub fn manager_dialing_in(&self, ctx: Ctx, tweak: impl FnOnce(&mut ManagerOptions)) -> Arc<Manager> {
        let scheme = if self.host.starts_with("https") { "https" } else { "http" };
        let local = (0..10_000).map(|n| format!("{scheme}://local-{n}:9000")).find(|candidate| should_connect(candidate, &self.host)).unwrap();
        let mut manager_options = options(&local, vec![local.clone(), self.host.clone()]);
        tweak(&mut manager_options);
        new_manager(ctx, manager_options).unwrap()
    }

pub async fn accept(&self) -> FakeConnection {
        let (tcp, _) = tokio::time::timeout(TIMEOUT, self.listener.accept()).await.expect("no dial within 5s").unwrap();
        let mut stream: Box<dyn Wire> = match &self.tls {
            Some(config) => Box::new(tokio_rustls::TlsAcceptor::from(config.clone()).accept(tcp).await.expect("the TLS handshake")),
            None => Box::new(tcp),
        };
        let head = read_head(&mut stream).await;
        let key = head.lines().find_map(|line| line.strip_prefix("Sec-WebSocket-Key: ")).unwrap().trim().to_string();
        let reply = format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n", ws_accept_key(&key));
        stream.write_all(reply.as_bytes()).await.unwrap();
        FakeConnection { stream, request: ConnectReq::default(), queued: Default::default() }
    }

// The upgrade, the connect message and an accepting answer.
    pub async fn accept_connected(&self) -> FakeConnection {
        let mut connection = self.accept().await;
        connection.read_connect().await;
        connection.answer_connect(true, "").await;
        connection
    }
}

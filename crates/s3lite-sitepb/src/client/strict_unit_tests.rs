use super::*;
use crate::backend_fixture_tests::{KEY, SECRET};
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

fn client_config() -> Arc<rustls::ClientConfig> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    Arc::new(
        rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(rustls::RootCertStore::empty())
            .with_no_client_auth(),
    )
}

async fn stream_containing(byte: u8) -> DuplexStream {
    let (stream, mut writer) = tokio::io::duplex(1);
    writer.write_u8(byte).await.unwrap();
    stream
}

fn uri() -> http::Uri {
    http::Uri::from_static("http://ignored.test")
}

#[tokio::test]
async fn invalid_account_is_rejected_before_the_first_call() {
    let result = dial("peer.example.com:9000", false, None, "bad\nkey", SECRET);
    assert_eq!(result.err().unwrap().to_string(), "bad account name bad\nkey");
}

#[tokio::test]
async fn dial_rejects_invalid_peer_addresses_and_missing_tls_configuration() {
    let error = dial("peer host:9000", false, None, KEY, SECRET).err().unwrap();
    assert_eq!(error.to_string(), "bad peer address peer host:9000");

    let error = dial("-peer.example:9000", false, None, KEY, SECRET).err().unwrap();
    assert!(error.to_string().starts_with("bad peer name -peer.example:9000:"));

    let error = dial("peer.example:9000", true, None, KEY, SECRET).err().unwrap();
    assert_eq!(
        error.to_string(),
        "no TLS configuration for the https peer peer.example:9000"
    );
}

#[tokio::test]
async fn dial_constructs_lazy_clients_when_the_peer_port_is_omitted() {
    assert!(dial("peer.example", false, None, KEY, SECRET).is_ok());
    assert!(dial("[2001:db8::1]", true, Some(client_config()), KEY, SECRET).is_ok());
}

#[test]
fn http2_setup_preserves_the_callers_tls_configuration() {
    let mut config = client_config();
    Arc::get_mut(&mut config).unwrap().alpn_protocols.push(b"http/1.1".to_vec());

    let configured = with_h2(Arc::clone(&config));

    assert_eq!(configured.alpn_protocols, [b"h2".to_vec()]);
    assert_eq!(config.alpn_protocols, [b"http/1.1".to_vec()]);
}

#[tokio::test]
async fn dial_accepts_tls_configuration_that_already_offers_http2() {
    let mut config = client_config();
    let protocols = vec![b"http/1.1".to_vec(), b"h2".to_vec()];
    Arc::get_mut(&mut config).unwrap().alpn_protocols.clone_from(&protocols);

    let with_http2 = with_h2(Arc::clone(&config));
    assert!(Arc::ptr_eq(&config, &with_http2));
    assert_eq!(with_http2.alpn_protocols, protocols);
    assert!(dial("peer.example.com", true, Some(config), KEY, SECRET).is_ok());
}

#[tokio::test]
async fn one_use_connector_returns_the_supplied_stream_then_refuses_reuse() {
    let mut connector = over_connector(stream_containing(17).await);
    let mut stream = connector.call(uri()).await.unwrap().into_inner();
    assert_eq!(stream.read_u8().await.unwrap(), 17);

    let error = connector.call(uri()).await.err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::Other);
    assert_eq!(error.to_string(), "the stream was used already");
}

#[tokio::test]
async fn dial_connector_returns_the_plain_stream_even_if_nodelay_fails() {
    let mut connector = connector_for(DialCase::Plain);
    let mut stream = connector.call(uri()).await.unwrap().into_inner();
    assert_eq!(stream.read_u8().await.unwrap(), 21);
}

#[tokio::test]
async fn dial_connector_reports_tcp_failure_before_configuring_a_socket() {
    let mut connector = connector_for(DialCase::TcpRefused);
    let error = connector.call(uri()).await.err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::ConnectionRefused);
    assert_eq!(error.to_string(), "peer refused TCP");
}

#[tokio::test]
async fn dial_connector_returns_the_secured_stream_or_the_handshake_error() {
    let mut connector = connector_for(DialCase::Secured);
    let mut secured = connector.call(uri()).await.unwrap().into_inner();
    assert_eq!(secured.read_u8().await.unwrap(), 23);

    let mut connector = connector_for(DialCase::TlsRejected);
    let error = connector.call(uri()).await.err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert_eq!(error.to_string(), "peer TLS rejected");
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DialCase {
    Plain,
    TcpRefused,
    Secured,
    TlsRejected,
}

fn connector_for(case: DialCase) -> impl Service<http::Uri, Response = TokioIo<Box<dyn Stream>>, Error = io::Error, Future: Send> + Send {
    let name = ServerName::try_from("peer.example.com").unwrap();
    let secure = case != DialCase::Plain;
    let address = if secure { "peer.example.com:443" } else { "peer.example.com:80" };
    let tls = secure.then(|| TlsConnector::from(client_config()));
    let nodelay_set = Arc::new(AtomicBool::new(false));
    let set_nodelay = Arc::clone(&nodelay_set);
    dial_connector(
        address.into(),
        name.clone(),
        tls,
        move |actual_address| async move {
            assert_eq!(actual_address, address);
            tokio::task::yield_now().await;
            if case == DialCase::TcpRefused {
                return Err(io::Error::new(io::ErrorKind::ConnectionRefused, "peer refused TCP"));
            }
            Ok(stream_containing(21).await)
        },
        move |_, enabled| {
            assert!(case != DialCase::TcpRefused && enabled);
            set_nodelay.store(true, Ordering::Relaxed);
            if case == DialCase::Plain {
                return Err(io::Error::other("TCP_NODELAY failed"));
            }
            Ok(())
        },
        move |_, actual_name, mut tcp: DuplexStream| {
            assert!(matches!(case, DialCase::Secured | DialCase::TlsRejected));
            assert!(nodelay_set.load(Ordering::Relaxed));
            assert_eq!(actual_name, name);
            async move {
                tokio::task::yield_now().await;
                assert_eq!(tcp.read_u8().await.unwrap(), 21);
                if case == DialCase::TlsRejected {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "peer TLS rejected"));
                }
                Ok(stream_containing(23).await)
            }
        },
    )
}

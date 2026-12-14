use super::dial;
use rustls::ServerConfig;
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;

const CA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../s3lite-testkit/fixtures/tls/ca.crt");
const OTHER_CA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../s3lite-testkit/fixtures/tls-client/ca.crt");
const LEAF: &[u8] = include_bytes!("../../../../../../s3lite-testkit/fixtures/tls/leaf.crt");
const LEAF_KEY: &[u8] = include_bytes!("../../../../../../s3lite-testkit/fixtures/tls/leaf.p8");
const SSL_REQUEST_CODE: u32 = 80_877_103;
const ASK_FOR_SCRAM: &[u8] = b"R\0\0\0\x17\0\0\0\x0aSCRAM-SHA-256\0\0";
const WELCOME: [u8; 15] = [b'R', 0, 0, 0, 8, 0, 0, 0, 0, b'Z', 0, 0, 0, 5, b'I'];

async fn server(offers_tls: bool) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (socket, _) = listener.accept().await.unwrap();
            tokio::spawn(serve(socket, offers_tls));
        }
    });
    port
}

async fn serve(mut socket: TcpStream, offers_tls: bool) {
    let mut first = message(&mut socket).await;
    if first.starts_with(&SSL_REQUEST_CODE.to_be_bytes()) {
        socket.write_all(if offers_tls { b"S" } else { b"N" }).await.unwrap();
        if offers_tls {
            return serve_encrypted(socket).await;
        }
        first = message(&mut socket).await;
    }
    if !first.is_empty() {
        welcome(socket).await;
    }
}

async fn serve_encrypted(socket: TcpStream) {
    let Ok(mut session) = acceptor().accept(socket).await else { return };
    message(&mut session).await;
    welcome(session).await;
}

fn acceptor() -> TlsAcceptor {
    acceptor_of(rustls::ALL_VERSIONS)
}

fn acceptor_of(versions: &[&'static rustls::SupportedProtocolVersion]) -> TlsAcceptor {
    let chain = CertificateDer::pem_slice_iter(LEAF).collect::<Result<Vec<_>, _>>().unwrap();
    let key = PrivateKeyDer::from_pem_slice(LEAF_KEY).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(versions)
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .unwrap();
    TlsAcceptor::from(Arc::new(config))
}

async fn message(stream: &mut (impl AsyncRead + Unpin)) -> Vec<u8> {
    let Ok(length) = stream.read_u32().await else { return Vec::new() };
    let mut body = vec![0; length as usize - 4];
    stream.read_exact(&mut body).await.unwrap();
    body
}

async fn welcome(mut stream: impl AsyncRead + AsyncWrite + Unpin) {
    stream.write_all(&WELCOME).await.unwrap();
    let mut ignored = Vec::new();
    let _ = stream.read_to_end(&mut ignored).await;
}

fn outcome(port: u16, settings: &str) -> Result<(), String> {
    let conn_string = format!("port={port} user=archive dbname=events {settings}");
    dial(&conn_string).map(|connection| assert!(!connection.is_closed())).map_err(|error| format!("{error:#}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_encrypting_mode_connects_to_a_server_with_any_certificate() {
    let port = server(true).await;

    for settings in ["host=127.0.0.1", "host=127.0.0.1 sslmode=prefer", "hostaddr=127.0.0.1"] {
        assert_eq!(outcome(port, settings), Ok(()), "{settings}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_mode_that_allows_plain_text_connects_to_a_server_without_tls() {
    let port = server(false).await;

    let refusal = outcome(port, "host=127.0.0.1").unwrap_err();
    assert!(refusal.contains("server does not support TLS"), "{refusal}");
    for settings in ["host=127.0.0.1 sslmode=prefer", "host=127.0.0.1 sslmode=disable"] {
        assert_eq!(outcome(port, settings), Ok(()), "{settings}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn verify_ca_checks_the_issuer_and_verify_full_the_host_name_too() {
    let port = server(true).await;
    let elsewhere = "host=db.internal hostaddr=127.0.0.1";
    let named = "host=localhost hostaddr=127.0.0.1";

    assert_eq!(outcome(port, &format!("{elsewhere} sslmode=verify-ca sslrootcert='{CA}'")), Ok(()));
    assert_eq!(outcome(port, &format!("{named} sslmode=verify-full sslrootcert='{CA}'")), Ok(()));
    for settings in [
        format!("{elsewhere} sslmode=verify-full sslrootcert='{CA}'"),
        format!("{named} sslmode=verify-ca sslrootcert='{OTHER_CA}'"),
        format!("{named} sslmode=require sslrootcert='{OTHER_CA}'"),
        format!("{named} sslmode=verify-full"),
    ] {
        let refusal = outcome(port, &settings).unwrap_err();

        assert!(refusal.contains("invalid peer certificate"), "{settings}: {refusal}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_root_certificate_file_that_gives_no_authority_is_refused() {
    for (path, complaint) in [
        ("/nowhere/ca.pem", "unable to read sslrootcert"),
        (concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"), "no certificate in sslrootcert"),
    ] {
        let refusal = outcome(1, &format!("host=127.0.0.1 sslrootcert='{path}'")).unwrap_err();

        assert!(refusal.contains(complaint), "{refusal}");
    }
}

async fn tls12_server_asking_for_scram() -> (u16, tokio::task::JoinHandle<Vec<u8>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let answer = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        message(&mut socket).await;
        socket.write_all(b"S").await.unwrap();
        let mut session = acceptor_of(&[&rustls::version::TLS12]).accept(socket).await.unwrap();
        message(&mut session).await;
        session.write_all(ASK_FOR_SCRAM).await.unwrap();
        session.read_u8().await.unwrap();
        message(&mut session).await
    });
    (port, answer)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tls_1_2_session_authenticates_with_scram_without_channel_binding() {
    let (port, answer) = tls12_server_asking_for_scram().await;

    assert!(outcome(port, "host=127.0.0.1 password=secret").is_err(), "the server hangs up mid-authentication");

    assert!(answer.await.unwrap().starts_with(b"SCRAM-SHA-256\0"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_host_that_is_no_name_cannot_be_dialed_over_tls() {
    let port = server(true).await;

    let refusal = outcome(port, "host='not a name' hostaddr=127.0.0.1").unwrap_err();

    assert!(refusal.contains("TLS"), "{refusal}");
}

#[test]
fn a_connection_string_with_an_unknown_ssl_mode_is_refused_before_anything_is_dialed() {
    let error = dial("host=pg.example sslmode=sometimes").err().expect("the mode is not one of the server");
    assert!(error.to_string().contains("unsupported sslmode `sometimes`"), "{error:#}");
}

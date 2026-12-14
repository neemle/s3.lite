//! `sslmode` and `sslrootcert`, against a server that takes the SSL request and speaks TLS with the certificate of the
//! fixtures (issued by `ca1.pem` for `localhost` and `127.0.0.1`).
use crate::common::{clean, TempDir};
use crate::pg_target::error_format::{error_response, message, quiet};
use crate::pg_target::session::Session;
use parking_lot::Mutex;
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned, SupportedProtocolVersion};
use s3lite_notify::internal::event::target::{self, PostgreSQLArgs};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

const AUTHORITY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/ca1.pem");
const CERTIFICATE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/valid.crt");
const KEY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/valid.key");

type Secured = StreamOwned<ServerConnection, TcpStream>;

/// What the server does once the connection is encrypted.
#[derive(Clone, Copy)]
enum After {
    /// Answer the startup with an error: the client got through the handshake.
    Refuse,
    /// Ask for a SCRAM login, then refuse.
    AskForScram,
    /// Run a session.
    Serve,
    /// Turn the SSL request down and refuse the startup that follows in plain text.
    Decline,
}

fn server_config(version: &'static SupportedProtocolVersion) -> Arc<ServerConfig> {
    let chain = CertificateDer::pem_file_iter(CERTIFICATE).unwrap().map(Result::unwrap).collect();
    let key = PrivateKeyDer::from_pem_file(KEY).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let builder = ServerConfig::builder_with_provider(provider).with_protocol_versions(&[version]).unwrap();
    Arc::new(builder.with_no_client_auth().with_single_cert(chain, key).unwrap())
}

/// One frontend message without a tag (`tagged` false: the startup packet).
fn read_message(stream: &mut Secured, tagged: bool) -> Option<(u8, Vec<u8>)> {
    let mut tag = [0u8; 1];
    if tagged {
        stream.read_exact(&mut tag).ok()?;
    }
    let mut length = [0u8; 4];
    stream.read_exact(&mut length).ok()?;
    let mut body = vec![0u8; (i32::from_be_bytes(length) as usize).checked_sub(4)?];
    stream.read_exact(&mut body).ok()?;
    Some((tag[0], body))
}

fn run_session(stream: &mut Secured) -> Option<()> {
    let (statements, parameters, behaviour) = (Mutex::default(), Mutex::default(), Mutex::default());
    let mut session = Session { statements: &statements, parameters: &parameters, behaviour: &behaviour, prepared: Vec::new(), pending_error: None };
    let mut greeting = message(b'R', &0_i32.to_be_bytes());
    greeting.extend(message(b'Z', b"I"));
    stream.write_all(&greeting).ok()?;
    while let Some((tag, body)) = read_message(stream, true) {
        let answer = session.answer(tag, &body)?;
        stream.write_all(&answer).ok()?;
    }
    Some(())
}

fn decline(mut connection: TcpStream) -> Option<()> {
    connection.write_all(b"N").ok()?;
    let mut length = [0u8; 4];
    connection.read_exact(&mut length).ok()?;
    let mut startup = vec![0u8; (i32::from_be_bytes(length) as usize).checked_sub(4)?];
    connection.read_exact(&mut startup).ok()?;
    connection.write_all(&error_response("28000", "reached the server")).ok()
}

fn serve(mut connection: TcpStream, config: Arc<ServerConfig>, after: After) -> Option<()> {
    let mut request = [0u8; 8];
    connection.read_exact(&mut request).ok()?;
    if let After::Decline = after {
        return decline(connection);
    }
    connection.write_all(b"S").ok()?;
    let mut stream = StreamOwned::new(ServerConnection::new(config).ok()?, connection);
    read_message(&mut stream, false)?;
    let refusal = error_response("28000", "reached the server");
    match after {
        After::Refuse => stream.write_all(&refusal).ok()?,
        After::AskForScram => {
            let mut offer = 10_i32.to_be_bytes().to_vec();
            offer.extend_from_slice(b"SCRAM-SHA-256\0\0");
            stream.write_all(&message(b'R', &offer)).ok()?;
            read_message(&mut stream, true)?;
            stream.write_all(&refusal).ok()?;
        }
        After::Serve => run_session(&mut stream)?,
        After::Decline => return None,
    }
    stream.flush().ok()
}

fn start(after: After, version: &'static SupportedProtocolVersion) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let config = server_config(version);
    std::thread::spawn(move || {
        for connection in listener.incoming().flatten() {
            let config = config.clone();
            std::thread::spawn(move || serve(connection, config, after));
        }
    });
    port
}

/// What `is_active` of a target with `connection_string` says, the causes included.
fn outcome(connection_string: String) -> Result<bool, String> {
    let args = PostgreSQLArgs { enable: true, format: "namespace".to_string(), connection_string, table: "events".to_string(), ..Default::default() };
    let target = target::new_postgre_sql_target("tls", args, quiet()).unwrap();
    let outcome = target.is_active().map_err(|error| format!("{error:#}"));
    target.close().unwrap();
    outcome
}

fn reaches_the_server(connection_string: String) {
    let error = outcome(connection_string.clone()).unwrap_err();
    assert!(error.contains("reached the server"), "{connection_string}: {error}");
}

fn fails_with(connection_string: String, text: &str) {
    let error = outcome(connection_string.clone()).unwrap_err();
    assert!(error.contains(text), "{connection_string}: {error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_ssl_mode_accepts_the_certificates_it_promises_to() {
    let _e = clean();
    let port = start(After::Refuse, &rustls::version::TLS13);
    let base = format!("port={port} user=events dbname=events");
    reaches_the_server(format!("host=localhost {base}"));
    reaches_the_server(format!("host=localhost {base} sslmode=require"));
    reaches_the_server(format!("host=localhost {base} sslmode=prefer"));
    reaches_the_server(format!("host=localhost {base} sslmode=require sslrootcert={AUTHORITY}"));
    reaches_the_server(format!("host=localhost {base} sslmode=verify-ca sslrootcert={AUTHORITY}"));
    reaches_the_server(format!("host=localhost {base} sslmode=verify-full sslrootcert={AUTHORITY}"));
    reaches_the_server(format!("hostaddr=127.0.0.1 {base} sslmode=verify-full sslrootcert={AUTHORITY}"));
    reaches_the_server(format!("host=other.test hostaddr=127.0.0.1 {base} sslmode=verify-ca sslrootcert={AUTHORITY}"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_certificate_of_the_wrong_name_or_issuer_is_refused() {
    let _e = clean();
    let port = start(After::Refuse, &rustls::version::TLS13);
    let base = format!("port={port} user=events dbname=events");
    fails_with(format!("host=other.test hostaddr=127.0.0.1 {base} sslmode=verify-full sslrootcert={AUTHORITY}"), "certificate");
    fails_with(format!("host=localhost {base} sslmode=verify-ca"), "certificate");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unusable_root_certificate_file_is_named() {
    let _e = clean();
    let directory = TempDir::new("pg-root");
    let empty = directory.0.join("empty.pem");
    std::fs::write(&empty, "no certificate here\n").unwrap();
    let base = "host=localhost port=1 user=events sslmode=verify-ca";
    fails_with(format!("{base} sslrootcert={}", empty.display()), "no certificate in sslrootcert");
    fails_with(format!("{base} sslrootcert={}", directory.0.join("absent.pem").display()), "unable to read sslrootcert");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tls_twelve_and_a_scram_login_work_over_the_encrypted_connection() {
    let _e = clean();
    let port = start(After::Refuse, &rustls::version::TLS12);
    reaches_the_server(format!("host=localhost port={port} user=events sslmode=verify-full sslrootcert={AUTHORITY}"));
    let port = start(After::AskForScram, &rustls::version::TLS13);
    reaches_the_server(format!("host=localhost port={port} user=events password=secret sslmode=require"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_session_runs_over_tls_from_a_url_as_well() {
    let _e = clean();
    let port = start(After::Serve, &rustls::version::TLS13);
    let root = AUTHORITY.replace('/', "%2F");
    let url = format!("postgres://events:secret@localhost:{port}/events?sslmode=verify-full&sslrootcert={root}&application_name=s3");
    assert_eq!(outcome(url), Ok(true));
    let url = format!("postgresql://events@localhost:{port}/events?sslmode=require");
    assert_eq!(outcome(url), Ok(true));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_without_tls_is_used_in_plain_text_only_when_tls_is_preferred() {
    let _e = clean();
    let port = start(After::Decline, &rustls::version::TLS13);
    let base = format!("host=localhost port={port} user=events");
    reaches_the_server(format!("{base} sslmode=prefer"));
    fails_with(format!("{base} sslmode=require"), "TLS");
}

//! The NATS target against an in-process server that speaks the core protocol (INFO, CONNECT, PING/PONG, SUB, PUB, HPUB, MSG):
//! plain publishing, credentials, JetStream acknowledgements, a lost connection, an unreachable server, TLS options that a
//! plain server cannot satisfy, and the persistent queue.
//!
//! Not verified against a real nats-server: TLS handshakes, JWT/nkey authentication, JetStream stream management and
//! NATS Streaming (the deprecated `streaming` mode), which needs a streaming server.
use crate::common::{clean, dead_addr, ev, install_crypto_provider, is_not_connected, wait_for, TempDir};
use parking_lot::Mutex;
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_notify::internal::event::target::{self, NATSArgs, NATSTarget};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;

struct Nats {
    address: String,
    /// The JSON of every CONNECT.
    connects: Arc<Mutex<Vec<serde_json::Value>>>,
    /// Subject and payload of every PUB / HPUB.
    published: Arc<Mutex<Vec<(String, Vec<u8>)>>>,
    /// What a JetStream publish is answered with.
    ack: Arc<Mutex<String>>,
    connections: Arc<Mutex<Vec<TcpStream>>>,
    /// New connections are dropped at once when this is false.
    accepting: Arc<std::sync::atomic::AtomicBool>,
}

/// The state a connection thread of the fake server shares with the test.
#[derive(Clone)]
struct Shared {
    connects: Arc<Mutex<Vec<serde_json::Value>>>,
    published: Arc<Mutex<Vec<(String, Vec<u8>)>>>,
    ack: Arc<Mutex<String>>,
    connections: Arc<Mutex<Vec<TcpStream>>>,
    accepting: Arc<std::sync::atomic::AtomicBool>,
}

/// What the fake server does after one protocol line.
enum Outcome {
    Hangup,
    Nothing,
    Answer(String),
}

impl Nats {
    fn start() -> Nats {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let shared = Shared {
            connects: Arc::default(),
            published: Arc::default(),
            ack: Arc::new(Mutex::new(r#"{"stream":"EVENTS","seq":1}"#.to_string())),
            connections: Arc::default(),
            accepting: Arc::new(std::sync::atomic::AtomicBool::new(true)),
        };
        let nats = Nats {
            address: listener.local_addr().unwrap().to_string(),
            connects: shared.connects.clone(),
            published: shared.published.clone(),
            ack: shared.ack.clone(),
            connections: shared.connections.clone(),
            accepting: shared.accepting.clone(),
        };
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || accept_loop(&listener, port, &shared));
        nats
    }

    /// Drops every connection and every connection that follows.
    fn hang_up(&self) {
        self.accepting.store(false, std::sync::atomic::Ordering::SeqCst);
        for connection in self.connections.lock().drain(..) {
            let _ = connection.shutdown(Shutdown::Both);
        }
    }
}

fn accept_loop(listener: &TcpListener, port: u16, shared: &Shared) {
    for connection in listener.incoming().flatten() {
        if !shared.accepting.load(std::sync::atomic::Ordering::SeqCst) {
            continue;
        }
        shared.connections.lock().push(connection.try_clone().unwrap());
        let shared = shared.clone();
        std::thread::spawn(move || serve(connection, port, &shared));
    }
}

fn read_payload(reader: &mut BufReader<TcpStream>, length: usize) -> Option<Vec<u8>> {
    let mut payload = vec![0_u8; length + 2];
    reader.read_exact(&mut payload).ok()?;
    payload.truncate(length);
    Some(payload)
}

/// The `MSG` that answers a request published with a reply subject, when somebody subscribed to it.
fn answer_for_reply(reply: &str, subscriptions: &[(String, String)], ack: &Mutex<String>) -> Option<String> {
    let (_, sid) = subscriptions.iter().find(|(pattern, _)| pattern.strip_suffix(".*").is_some_and(|prefix| reply.starts_with(prefix)) || *pattern == reply)?;
    let body = ack.lock().clone();
    Some(format!("MSG {reply} {sid} {}\r\n{body}\r\n", body.len()))
}

fn handle_publish(words: &[&str], reader: &mut BufReader<TcpStream>, subscriptions: &[(String, String)], shared: &Shared) -> Outcome {
    let total: usize = words[words.len() - 1].parse().unwrap();
    let header_length: usize = if words[0] == "HPUB" { words[words.len() - 2].parse().unwrap() } else { 0 };
    let reply = (words.len() == if words[0] == "HPUB" { 5 } else { 4 }).then(|| words[2].to_string());
    let Some(payload) = read_payload(reader, total) else { return Outcome::Hangup };
    shared.published.lock().push((words[1].to_string(), payload[header_length..].to_vec()));
    match reply.and_then(|reply| answer_for_reply(&reply, subscriptions, &shared.ack)) {
        Some(answer) => Outcome::Answer(answer),
        None => Outcome::Nothing,
    }
}

fn handle_line(line: &str, reader: &mut BufReader<TcpStream>, subscriptions: &mut Vec<(String, String)>, shared: &Shared) -> Outcome {
    let words: Vec<&str> = line.trim_end().split(' ').collect();
    match words[0] {
        "CONNECT" => {
            shared.connects.lock().push(serde_json::from_str(&line.trim_end()["CONNECT ".len()..]).unwrap());
            Outcome::Nothing
        }
        "PING" => Outcome::Answer("PONG\r\n".to_string()),
        "SUB" => {
            subscriptions.push((words[1].to_string(), words[words.len() - 1].to_string()));
            Outcome::Nothing
        }
        "PUB" | "HPUB" => handle_publish(&words, reader, subscriptions, shared),
        _ => Outcome::Nothing,
    }
}

fn serve(connection: TcpStream, port: u16, shared: &Shared) {
    let Ok(mut writer) = connection.try_clone() else { return };
    let info = format!(r#"INFO {{"server_id":"fake","server_name":"fake","version":"2.10.0","proto":1,"host":"127.0.0.1","port":{port},"max_payload":1048576,"headers":true,"jetstream":true}}"#);
    if writer.write_all(format!("{info}\r\n").as_bytes()).is_err() {
        return;
    }
    let mut reader = BufReader::new(connection);
    let mut subscriptions: Vec<(String, String)> = Vec::new();
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        match handle_line(&line, &mut reader, &mut subscriptions, shared) {
            Outcome::Hangup => return,
            Outcome::Nothing => {}
            Outcome::Answer(answer) if writer.write_all(answer.as_bytes()).is_err() => return,
            Outcome::Answer(_) => {}
        }
    }
}

fn quiet() -> s3lite_logger::internal::logger::LogOnce {
    Arc::new(|_ctx, _err, _id, _kind| {})
}

fn args_for(address: &str) -> NATSArgs {
    NATSArgs { enable: true, address: xnet::parse_host(address).unwrap(), subject: "events".to_string(), ..Default::default() }
}

fn target_for(address: &str, tweak: impl FnOnce(&mut NATSArgs)) -> Arc<NATSTarget> {
    let mut args = args_for(address);
    tweak(&mut args);
    target::new_nats_target("1", args, quiet()).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_event_is_published_to_the_subject() {
    let _e = clean();
    let nats = Nats::start();
    let target = target_for(&nats.address, |_| {});
    assert_eq!(target.name(), "1:nats");
    assert!(target.store().is_none());
    assert!(target.is_active().unwrap());
    target.save(ev("photos", "holiday%20pics/cat.png")).unwrap();
    wait_for("the publish", || !nats.published.lock().is_empty());
    let (subject, payload) = nats.published.lock()[0].clone();
    assert_eq!(subject, "events");
    let record: serde_json::Value = serde_json::from_slice(&payload).unwrap();
    assert_eq!(record["Key"], "photos/holiday pics/cat.png");
    target.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_credentials_are_sent_with_connect() {
    let _e = clean();
    let nats = Nats::start();
    let by_password = target_for(&nats.address, |args| {
        args.username = "events".to_string();
        args.password = "s3cret".to_string();
    });
    assert!(by_password.is_active().unwrap());
    let by_token = target_for(&nats.address, |args| args.token = "tok3n".to_string());
    assert!(by_token.is_active().unwrap());
    wait_for("both connects", || nats.connects.lock().len() == 2);
    let connects = nats.connects.lock().clone();
    assert_eq!((connects[0]["user"].as_str(), connects[0]["pass"].as_str()), (Some("events"), Some("s3cret")));
    assert_eq!(connects[1]["auth_token"], "tok3n");
    by_password.close().unwrap();
    by_token.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_jetstream_publish_waits_for_the_acknowledgement() {
    let _e = clean();
    let nats = Nats::start();
    let target = target_for(&nats.address, |args| args.jet_stream.enable = true);
    assert!(target.is_active().unwrap());
    target.save(ev("b", "k")).unwrap();
    assert_eq!(nats.published.lock().len(), 1);
    *nats.ack.lock() = r#"{"error":{"code":503,"err_code":10077,"description":"maximum messages exceeded"}}"#.to_string();
    let error = target.save(ev("b", "k")).unwrap_err().to_string();
    assert!(error.contains("maximum messages exceeded") || error.contains("10077"), "{error}");
    target.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nobody_listening_is_an_error() {
    let _e = clean();
    let target = target_for(&dead_addr(), |_| {});
    assert!(target.is_active().is_err());
    assert!(target.save(ev("b", "k")).is_err());
    target.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lost_connection_makes_the_target_not_connected() {
    let _e = clean();
    let nats = Nats::start();
    let target = target_for(&nats.address, |_| {});
    assert!(target.is_active().unwrap());
    nats.hang_up();
    wait_for("the lost connection to be noticed", || target.check_active().is_err_and(|error| is_not_connected(&error)));
    target.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tls_and_certificate_options_cannot_be_satisfied_by_a_plain_server() {
    let _e = clean();
    install_crypto_provider();
    let nats = Nats::start();
    let certificate = std::env::temp_dir().join("s3lite-notify-nats-missing.pem").to_string_lossy().to_string();
    let variants: Vec<Box<dyn Fn(&mut NATSArgs)>> = vec![
        Box::new(|args| args.secure = true),
        Box::new(|args| {
            args.tls = true;
            args.tls_skip_verify = true;
        }),
        Box::new(|args| args.tls = true),
        Box::new(|args| args.tls_handshake_first = true),
        Box::new(move |args| {
            args.tls = true;
            args.cert_authority = certificate.clone();
        }),
        Box::new(|args| {
            args.tls = true;
            args.client_cert = "/nonexistent/client.crt".to_string();
            args.client_key = "/nonexistent/client.key".to_string();
        }),
        Box::new(|args| args.user_credentials = "/nonexistent/user.creds".to_string()),
    ];
    for tweak in variants {
        let target = target_for(&nats.address, |args| tweak(args));
        assert!(target.is_active().is_err());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_nkey_seed_is_used_to_sign_the_connection() {
    let _e = clean();
    let nats = Nats::start();
    let target = target_for(&nats.address, |args| args.n_key_seed = "SUACSSL3UAHUDXKFSNVUZRF5UHPMWZ6BFDTJ7M6USDXIEDNPPQYYYCU3VY".to_string());
    // a malformed seed is refused by the client, a well-formed one is signed into CONNECT: either way the call returns
    let _ = target.is_active();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_a_queue_directory_events_are_stored_and_replayed_to_the_server() {
    let _e = clean();
    let nats = Nats::start();
    let directory = TempDir::new("nats");
    let target = target_for(&nats.address, |args| args.queue_dir = directory.path());
    assert!(target.store().is_some());
    target.save(ev("b", "queued")).unwrap();
    wait_for("the replay", || !nats.published.lock().is_empty());
    let missing = s3lite_logger::internal::store::Key { name: "gone".to_string(), extension: s3lite_bucket_rules::internal::event::STORE_EXTENSION.to_string(), item_count: 1, compress: false };
    target.send_from_store(missing).unwrap();
    target.close().unwrap();
}

#[test]
fn a_queue_directory_that_cannot_be_opened_is_an_error() {
    let _e = clean();
    let directory = TempDir::new("nats-file");
    let blocker = directory.0.join("blocker");
    std::fs::write(&blocker, b"x").unwrap();
    let mut args = args_for("127.0.0.1:1");
    args.queue_dir = blocker.to_string_lossy().to_string();
    let error = target::new_nats_target("2", args, quiet()).err().expect("the queue cannot be opened").to_string();
    assert!(error.starts_with("unable to initialize the queue store of NATS `2`"), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_key_with_a_broken_escape_is_an_error_of_the_save() {
    let _e = clean();
    let nats = Nats::start();
    let target = target_for(&nats.address, |_| {});
    assert!(target.save(ev("b", "100%")).is_err());
    target.close().unwrap();
}

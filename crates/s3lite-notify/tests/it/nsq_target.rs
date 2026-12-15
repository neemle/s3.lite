//! The NSQ target against an in-process nsqd (V2 protocol: `  V2`, `NOP`, `PUB`): publishing, error frames, reconnecting,
//! offline detection and the persistent queue.
//!
//! Not verified against a real nsqd: IDENTIFY negotiation, heartbeats and TLS (the target speaks plain TCP and refuses `tls`).
use crate::common::{clean, dead_addr, ev, wait_for, TempDir};
use parking_lot::Mutex;
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_notify::internal::event::target::{self, NSQArgs, NSQArgsTLS, NSQTarget};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// What the nsqd answers to a PUB.
#[derive(Clone, Copy, PartialEq)]
enum Reply {
    Ok,
    /// An error frame with this text.
    Error(&'static str),
    /// Closes the connection without an answer.
    HangUp,
    /// Answers with the header of a frame that is never completed.
    Truncated,
    /// Closes the connection as soon as it sees a NOP; publishes are answered.
    HangUpOnNop,
}

struct Nsqd {
    address: String,
    /// `NOP` and `PUB <topic>` lines in arrival order.
    commands: Arc<Mutex<Vec<String>>>,
    bodies: Arc<Mutex<Vec<Vec<u8>>>>,
    reply: Arc<Mutex<Reply>>,
}

impl Nsqd {
    fn start() -> Nsqd {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let nsqd = Nsqd { address: listener.local_addr().unwrap().to_string(), commands: Arc::default(), bodies: Arc::default(), reply: Arc::new(Mutex::new(Reply::Ok)) };
        let (commands, bodies, reply) = (nsqd.commands.clone(), nsqd.bodies.clone(), nsqd.reply.clone());
        std::thread::spawn(move || {
            for connection in listener.incoming().flatten() {
                let (commands, bodies, reply) = (commands.clone(), bodies.clone(), reply.clone());
                std::thread::spawn(move || serve(connection, &commands, &bodies, &reply));
            }
        });
        nsqd
    }
}

fn read_line(connection: &mut TcpStream) -> Option<String> {
    let mut line = Vec::new();
    let mut byte = [0_u8; 1];
    while byte[0] != b'\n' {
        connection.read_exact(&mut byte).ok()?;
        line.push(byte[0]);
    }
    line.pop();
    Some(String::from_utf8_lossy(&line).to_string())
}

/// The body of a PUB: a length and that many bytes.
fn read_body(connection: &mut TcpStream) -> Option<Vec<u8>> {
    let mut length = [0_u8; 4];
    connection.read_exact(&mut length).ok()?;
    let mut body = vec![0_u8; u32::from_be_bytes(length) as usize];
    connection.read_exact(&mut body).ok()?;
    Some(body)
}

fn reply_frame(frame_type: u32, text: &str) -> Vec<u8> {
    let mut frame = ((text.len() + 4) as u32).to_be_bytes().to_vec();
    frame.extend_from_slice(&frame_type.to_be_bytes());
    frame.extend_from_slice(text.as_bytes());
    frame
}

fn serve(mut connection: TcpStream, commands: &Mutex<Vec<String>>, bodies: &Mutex<Vec<Vec<u8>>>, reply: &Mutex<Reply>) {
    let mut magic = [0_u8; 4];
    if connection.read_exact(&mut magic).is_err() {
        return;
    }
    while let Some(line) = read_line(&mut connection) {
        commands.lock().push(line.clone());
        if line == "NOP" && *reply.lock() == Reply::HangUpOnNop {
            return;
        }
        if !line.starts_with("PUB ") {
            continue;
        }
        let Some(body) = read_body(&mut connection) else { return };
        bodies.lock().push(body);
        let (frame_type, text) = match *reply.lock() {
            Reply::Ok | Reply::HangUpOnNop => (0_u32, "OK"),
            Reply::Truncated => {
                let _ = connection.write_all(&reply_frame(0, "OK")[..8]);
                return;
            }
            Reply::Error(text) => (1, text),
            Reply::HangUp => return,
        };
        if connection.write_all(&reply_frame(frame_type, text)).is_err() {
            return;
        }
    }
}

fn quiet() -> s3lite_logger::internal::logger::LogOnce {
    Arc::new(|_ctx, _err, _id, _kind| {})
}

fn args_for(address: &str) -> NSQArgs {
    NSQArgs { enable: true, nsqd_address: xnet::parse_host(address).unwrap(), topic: "events".to_string(), ..Default::default() }
}

fn target_for(address: &str, tweak: impl FnOnce(&mut NSQArgs)) -> Arc<NSQTarget> {
    let mut args = args_for(address);
    tweak(&mut args);
    target::new_nsq_target("1", args, quiet()).unwrap()
}

#[test]
fn an_event_is_published_as_a_json_log_record() {
    let _e = clean();
    let nsqd = Nsqd::start();
    let target = target_for(&nsqd.address, |_| {});
    assert_eq!(target.name(), "1:nsq");
    assert!(target.store().is_none());
    assert!(target.is_active().unwrap());
    target.save(ev("photos", "holiday%20pics/cat.png")).unwrap();
    wait_for("the publish", || !nsqd.bodies.lock().is_empty());
    assert!(nsqd.commands.lock().contains(&"PUB events".to_string()));
    let record: serde_json::Value = serde_json::from_slice(&nsqd.bodies.lock()[0]).unwrap();
    assert_eq!(record["EventName"], "s3:ObjectCreated:Put");
    assert_eq!(record["Key"], "photos/holiday pics/cat.png");
    assert_eq!(record["Records"].as_array().unwrap().len(), 1);
}

#[test]
fn an_error_frame_of_the_nsqd_is_an_error_of_the_save() {
    let _e = clean();
    let nsqd = Nsqd::start();
    *nsqd.reply.lock() = Reply::Error("E_BAD_TOPIC PUB topic name is not valid");
    let target = target_for(&nsqd.address, |_| {});
    let error = target.save(ev("b", "k")).unwrap_err().to_string();
    assert_eq!(error, "E_BAD_TOPIC PUB topic name is not valid", "the frame of the nsqd is the error text of the producer");
}

#[test]
fn a_dropped_connection_fails_one_save_and_the_next_one_reconnects() {
    let _e = clean();
    let nsqd = Nsqd::start();
    let target = target_for(&nsqd.address, |_| {});
    target.save(ev("b", "first")).unwrap();
    *nsqd.reply.lock() = Reply::HangUp;
    assert!(target.save(ev("b", "dropped")).is_err());
    *nsqd.reply.lock() = Reply::Ok;
    target.save(ev("b", "again")).unwrap();
    assert_eq!(nsqd.bodies.lock().len(), 3);
}

#[test]
fn nobody_listening_is_an_error_without_a_log_line() {
    let _e = clean();
    let address = dead_addr();
    let logged = Arc::new(AtomicBool::new(false));
    let seen = logged.clone();
    let once: s3lite_logger::internal::logger::LogOnce = Arc::new(move |_ctx, _err, _id, _kind| seen.store(true, Ordering::SeqCst));
    let target = target::new_nsq_target("2", args_for(&address), once).unwrap();
    let error = target.save(ev("b", "k")).unwrap_err().to_string();
    assert!(error.to_lowercase().contains("refused"), "{error}");
    assert!(!logged.load(Ordering::SeqCst), "a refused connection is an offline target, not a log line");
    assert!(target.close().is_ok());
}

#[test]
fn a_target_that_was_never_used_closes_quietly() {
    let _e = clean();
    let target = target_for("127.0.0.1:1", |_| {});
    target.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_a_queue_directory_events_are_stored_and_replayed_to_the_nsqd() {
    let _e = clean();
    let nsqd = Nsqd::start();
    let directory = TempDir::new("nsq");
    let target = target_for(&nsqd.address, |args| args.queue_dir = directory.path());
    assert!(target.store().is_some());
    target.save(ev("b", "queued")).unwrap();
    wait_for("the replay", || !nsqd.bodies.lock().is_empty());
    let record: serde_json::Value = serde_json::from_slice(&nsqd.bodies.lock()[0]).unwrap();
    assert_eq!(record["Key"], "b/queued");
    let missing = s3lite_logger::internal::store::Key { name: "gone".to_string(), extension: s3lite_bucket_rules::internal::event::STORE_EXTENSION.to_string(), item_count: 1, compress: false };
    target.send_from_store(missing).unwrap();
    target.close().unwrap();
}

#[test]
fn a_queue_directory_that_cannot_be_opened_is_an_error() {
    let _e = clean();
    let file = TempDir::new("nsq-file");
    let blocker = file.0.join("blocker");
    std::fs::write(&blocker, b"x").unwrap();
    let mut args = args_for("127.0.0.1:1");
    args.queue_dir = blocker.to_string_lossy().to_string();
    let error = target::new_nsq_target("3", args, quiet()).err().expect("the queue cannot be opened").to_string();
    assert!(error.starts_with("unable to initialize the queue store of NSQ `3`"), "{error}");
}

#[test]
fn tls_is_refused_because_the_target_speaks_plain_tcp() {
    let args = NSQArgs { tls: NSQArgsTLS { enable: true, skip_verify: true }, ..args_for("nsqd.test:4150") };
    assert_eq!(args.ensure_valid().unwrap_err().to_string(), "nsq: TLS to nsqd is not supported, the target speaks plain TCP");
}

#[test]
fn an_object_key_with_a_broken_escape_is_an_error_of_the_save() {
    let _e = clean();
    let nsqd = Nsqd::start();
    let target = target_for(&nsqd.address, |_| {});
    assert!(target.save(ev("b", "100%")).is_err());
    assert!(nsqd.bodies.lock().is_empty());
}

#[test]
fn a_target_checks_its_nsqd_before_it_was_ever_started() {
    let _e = clean();
    let nsqd = Nsqd::start();
    target_for(&nsqd.address, |_| {}).check_active().unwrap();
    wait_for("the NOP", || nsqd.commands.lock().contains(&"NOP".to_string()));
    let error = target_for(&dead_addr(), |_| {}).check_active().unwrap_err();
    assert!(crate::common::is_not_connected(&error), "{error}");
}

#[test]
fn a_reply_that_breaks_off_is_an_error_and_the_connection_is_dialed_again() {
    let _e = clean();
    let nsqd = Nsqd::start();
    let target = target_for(&nsqd.address, |_| {});
    target.save(ev("b", "first")).unwrap();
    *nsqd.reply.lock() = Reply::Truncated;
    assert!(target.save(ev("b", "cut")).is_err());
    *nsqd.reply.lock() = Reply::Ok;
    target.save(ev("b", "again")).unwrap();
    assert_eq!(nsqd.bodies.lock().len(), 3);
}

#[test]
fn a_nsqd_that_drops_the_connection_is_noticed_by_the_next_checks() {
    let _e = clean();
    let nsqd = Nsqd::start();
    let target = target_for(&nsqd.address, |_| {});
    assert!(target.is_active().unwrap());
    *nsqd.reply.lock() = Reply::HangUpOnNop;
    wait_for("the dropped connection to be noticed", || target.check_active().is_err());
    *nsqd.reply.lock() = Reply::Ok;
    target.check_active().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_full_queue_refuses_the_next_event() {
    let _e = clean();
    let directory = TempDir::new("nsq-full");
    let target = target_for(&dead_addr(), |args| {
        args.queue_dir = directory.path();
        args.queue_limit = 1;
    });
    target.quit_ch.cancel(); // no replay may run in the background
    target.save(ev("b", "one")).unwrap();
    let refusal = target.save(ev("b", "two")).unwrap_err().to_string();
    assert!(refusal.contains("limit"), "{refusal}");
    assert_eq!(target.store().unwrap().length(), 1);
}

#[test]
fn a_relative_queue_directory_is_refused_and_an_absolute_one_is_not() {
    let mut args = args_for("nsqd.test:4150");
    args.queue_dir = "/absolute/queue".to_string();
    args.ensure_valid().unwrap();
    args.queue_dir = "relative".to_string();
    assert_eq!(args.ensure_valid().unwrap_err().to_string(), "queueDir path should be absolute");
}

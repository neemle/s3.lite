//! `pkg::sftp` against pkg/sftp v3.16.1 (DOS-83): option validation and its error texts, the listener bound in
//! `NewServer`, the `SFTP Server listening on ...` info line, `ShutDown`. The SSH handshake itself is not part of this port
//! (see the spec node "Shim audit round 2 and S3 Select parity (DOS-83)").
use s3lite_gateway_ftp::pkg::sftp::{self, LogType, Logger, Options};
use s3lite_gateway_ftp::pkg::ssh_server::SshConfig;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Rec(Mutex<Vec<String>>);

impl Logger for Rec {
    fn Info(&self, tag: LogType, msg: &str) {
        self.0.lock().unwrap().push(format!("info {} {}", tag, msg));
    }
    fn Error(&self, tag: LogType, err: &anyhow::Error) {
        self.0.lock().unwrap().push(format!("error {} {}", tag, err));
    }
}

fn opts(port: i32) -> (Options, Arc<Rec>) {
    let rec = Arc::new(Rec::default());
    let o = Options {
        Port: port,
        PublicIP: "127.0.0.1".to_string(),
        Logger: Some(rec.clone()),
        SSHConfig: Some(Arc::new(SshConfig::default())),
        HandleSFTPSession: Some(Arc::new(|_c, _s| {})),
        ..Default::default()
    };
    (o, rec)
}

fn err_of(o: Options) -> String {
    match sftp::NewServer(o) {
        Ok(_) => String::new(),
        Err(e) => e.to_string(),
    }
}

#[test]
fn option_validation_texts() {
    let (mut o, _) = opts(19690);
    o.HandleSFTPSession = None;
    assert_eq!(err_of(o), "new connection handler is not defined");
    let (mut o, _) = opts(19690);
    o.SSHConfig = None;
    assert_eq!(err_of(o), "ssh Config is not defined");
    let (mut o, _) = opts(19690);
    o.Logger = None;
    assert_eq!(err_of(o), "logger interface is not defined");
    for port in [0, -1, 65536, 100000] {
        assert_eq!(err_of(opts(port).0), "port must not be 0 or bigger then 65535", "port {}", port);
    }
}

#[test]
fn log_type_values() {
    assert_eq!(sftp::ServerStarted.to_string(), "server-started");
    assert_eq!(sftp::ChannelNotSession.to_string(), "channel-not-session");
    assert_eq!(sftp::AcceptNetworkError.to_string(), "accept-network-error");
    assert_eq!(sftp::SSHKeyExchangeError.to_string(), "ssh-key-exchange-error");
    assert_eq!(sftp::AcceptChannelError.to_string(), "accept-channel-error");
}

#[tokio::test(flavor = "multi_thread")]
async fn listener_is_bound_by_new_server_and_logs_the_start() {
    let (o, rec) = opts(19691);
    let first = sftp::NewServer(o).expect("first server binds");
    // the port is taken as soon as NewServer returns (net.Listen in Go)
    let (o2, _) = opts(19691);
    assert_eq!(err_of(o2), "listen tcp 127.0.0.1:19691: bind: address already in use");
    let first = Arc::new(first);
    let f2 = first.clone();
    let h = tokio::spawn(async move { f2.Listen().await });
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(tokio::net::TcpStream::connect("127.0.0.1:19691").await.is_ok());
    first.ShutDown().unwrap();
    assert!(h.await.unwrap().is_ok());
    assert_eq!(rec.0.lock().unwrap()[0], "info server-started SFTP Server listening on 127.0.0.1:19691");
}

fn free_port() -> i32 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port() as i32
}

/// Regression: `ShutDown` right after an accept used to be lost (`notify_waiters` only wakes futures that exist), and
/// `Listen` then waited in `accept` for ever (the rare hang of `listener_is_bound_by_new_server_and_logs_the_start`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn shutdown_right_after_an_accept_always_ends_listen() {
    for round in 0..300 {
        let port = free_port();
        let (o, _) = opts(port);
        let server = Arc::new(sftp::NewServer(o).expect("bind"));
        let s2 = server.clone();
        let listen = tokio::spawn(async move { s2.Listen().await });
        let connect = tokio::spawn(async move { tokio::net::TcpStream::connect(("127.0.0.1", port as u16)).await });
        // no sleep: ShutDown lands anywhere between the accept and the next loop iteration
        tokio::task::yield_now().await;
        server.ShutDown().unwrap();
        let ended = tokio::time::timeout(std::time::Duration::from_secs(5), listen).await;
        assert!(matches!(ended, Ok(Ok(Ok(())))), "round {round}: Listen did not end after ShutDown: {ended:?}");
        let _ = connect.await;
    }
}

#[tokio::test]
async fn shutdown_before_listen_makes_listen_return_at_once() {
    let (o, rec) = opts(free_port());
    let server = sftp::NewServer(o).expect("bind");
    server.ShutDown().unwrap();
    let r = tokio::time::timeout(std::time::Duration::from_secs(5), server.Listen()).await;
    assert!(matches!(r, Ok(Ok(()))), "{r:?}");
    assert_eq!(rec.0.lock().unwrap().len(), 1, "only the start line is logged");
}

//! The FTP listener end to end over a real socket: a passive data connection can be opened by an IPv4 client.
use crate::fixture::*;
use s3lite_gateway_ftp::cmd::startFTPServer;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").expect("bind").local_addr().expect("addr").port()
}

async fn connect(port: u16) -> TcpStream {
    for _ in 0..100 {
        if let Ok(s) = TcpStream::connect(("127.0.0.1", port)).await {
            return s;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the FTP listener did not come up on {port}");
}

/// The reply line of the server (empty when it closed the control connection).
async fn reply(rd: &mut BufReader<tokio::net::tcp::OwnedReadHalf>) -> String {
    let mut line = String::new();
    tokio::time::timeout(Duration::from_secs(10), rd.read_line(&mut line)).await.expect("reply in time").expect("read");
    line
}

/// libunftp answers PASV only on an IPv4 local address; a listener bound to `[::]` gives it an IPv4-mapped IPv6 one, and it
/// then ends the control connection instead of answering (the gateway listens on IPv4 for that reason).
#[tokio::test]
async fn pasv_after_login_is_answered_and_the_control_connection_stays() {
    let port = free_port();
    let args = vec![format!("address=:{port}"), "passive-port-range=31000-31010".to_string()];
    tokio::spawn(startFTPServer(fixture().gw(), args));
    let (rd, mut wr) = connect(port).await.into_split();
    let mut rd = BufReader::new(rd);
    assert!(reply(&mut rd).await.starts_with("220"), "greeting");
    wr.write_all(format!("USER {USER}\r\n").as_bytes()).await.unwrap();
    assert!(reply(&mut rd).await.starts_with("331"));
    wr.write_all(format!("PASS {SECRET}\r\n").as_bytes()).await.unwrap();
    assert!(reply(&mut rd).await.starts_with("230"));
    wr.write_all(b"PASV\r\n").await.unwrap();
    let pasv = reply(&mut rd).await;
    assert!(pasv.starts_with("227"), "PASV answer: {pasv:?}");
    wr.write_all(b"PWD\r\n").await.unwrap();
    assert!(reply(&mut rd).await.starts_with("257"), "the control connection is still open");
}

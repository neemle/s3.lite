//! A listener that cannot accept and a dialer that cannot open a socket (no file descriptor left) say so. The limit is of the process, so the
//! case runs in a process of its own.
use s3lite_http::internal::http::{self as x, TCPOptions};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const CHILD: &str = "S3LITE_HTTP_TEST_ACCEPT_CHILD";

fn descriptor_limit() -> libc::rlimit {
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: a plain read of this process's own limit.
    assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) }, 0);
    limit
}

fn limit_descriptors(limit: libc::rlimit) {
    // SAFETY: a plain write of this process's own limit.
    assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) }, 0);
}

async fn accept_without_descriptors() {
    let (listener, errors) = x::new_http_listener(CancellationToken::new(), &["127.0.0.1:0".to_string()], TCPOptions::default()).await;
    assert!(errors.iter().all(Option::is_none));
    let listener = listener.unwrap();
    let address: std::net::SocketAddr = listener.addrs()[0];
    let client = tokio::net::TcpSocket::new_v4().unwrap();
    let limit = descriptor_limit();
    limit_descriptors(libc::rlimit { rlim_cur: 0, ..limit });
    listener.start();
    let _connection = client.connect(address).await.unwrap();
    let error = listener.accept_conn().await.err().unwrap();
    let dial = x::new_internode_dial_context(Duration::from_secs(5), TCPOptions::default());
    let undialed = dial(CancellationToken::new(), "tcp".to_string(), address.to_string()).await.err().unwrap();
    limit_descriptors(limit);
    let cause = error.downcast_ref::<std::io::Error>().and_then(std::io::Error::raw_os_error);
    assert_eq!(cause, Some(libc::EMFILE), "{error}");
    assert!(format!("{undialed:#}").contains("Too many open files"), "{undialed:#}");
    listener.close();
}

#[tokio::test]
async fn a_failing_accept_is_reported_to_the_caller() {
    if std::env::var_os(CHILD).is_some() {
        accept_without_descriptors().await;
        return;
    }
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .env(CHILD, "1")
        .args(["--exact", "accept_error::a_failing_accept_is_reported_to_the_caller", "--test-threads=1"])
        .output()
        .unwrap();
    let output = String::from_utf8_lossy(&result.stdout);
    assert!(result.status.success() && output.contains("1 passed"), "{output}\n{}", String::from_utf8_lossy(&result.stderr));
}

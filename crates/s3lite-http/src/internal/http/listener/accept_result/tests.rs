use super::AcceptResult;

#[test]
fn a_failed_accept_carries_the_error_and_nothing_else() {
    let result = AcceptResult::of(Err(std::io::Error::other("too many open files")));
    assert_eq!(result.err.unwrap().to_string(), "too many open files");
    assert!(result.conn.is_none() && result.remote.is_none() && result.local.is_none());
}

#[tokio::test]
async fn an_accepted_connection_carries_its_addresses() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let _client = tokio::net::TcpStream::connect(address).await.unwrap();
    let result = AcceptResult::of(listener.accept().await);
    assert!(result.err.is_none() && result.conn.is_some());
    assert_eq!(result.local, Some(address));
    assert_eq!(result.remote.unwrap().ip(), address.ip());
}

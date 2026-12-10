use crate::internal::event::target::postgresql::psql_tls::dial;
use crate::pkg::net as xnet;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn postgres_dial_reports_a_server_that_refuses_the_connection_string() {
    let failure = dial("host=127.0.0.1 port=1 dbname=events user=archive").err().unwrap();

    assert!(xnet::is_conn_refused_err(&failure), "unexpected dial failure: {failure}");
}

const SSL_REQUEST: [u8; 8] = [0, 0, 0, 8, 4, 210, 22, 47];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_target_without_an_sslmode_asks_the_server_for_tls() {
    use tokio::io::AsyncReadExt as _;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let first_bytes = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut first = [0; 8];
        socket.read_exact(&mut first).await.unwrap();
        first
    });
    let settings = super::PostgreSQLArgs {
        enable: true,
        connection_string: format!("host=127.0.0.1 port={port} dbname=events user=archive"),
        table: "events".into(),
        format: "access".into(),
        ..Default::default()
    };
    let target = super::new_postgre_sql_target("archive", settings, std::sync::Arc::new(|_, _, _, _| {})).unwrap();

    assert!(target.init().is_err(), "the fake server hangs up after the first message");

    assert_eq!(first_bytes.await.unwrap(), SSL_REQUEST, "the first message must be the request for TLS");
}
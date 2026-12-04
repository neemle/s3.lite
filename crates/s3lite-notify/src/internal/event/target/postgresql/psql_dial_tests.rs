use s3lite_notify_adapters::postgres::connect;
use crate::pkg::net as xnet;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn postgres_dial_reports_a_server_that_refuses_the_connection_string() {
    let failure = connect("host=127.0.0.1 port=1 dbname=events user=archive").err().unwrap();

    assert!(xnet::is_conn_refused_err(&failure), "unexpected dial failure: {failure}");
}
use super::is_nats_err_no_servers;
use s3lite_notify_adapters::nats::connect;
use crate::prelude::Error;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nats_dial_reports_a_server_that_refuses_the_connection() {
    let options = async_nats::ConnectOptions::new().max_reconnects(0);

    let failure: Error = connect(options, "127.0.0.1:1".into()).err().unwrap().into();

    assert!(is_nats_err_no_servers(&failure), "unexpected dial failure: {failure}");
}
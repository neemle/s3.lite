use super::connect_producer;
use crate::internal::event::target::kafka::is_kafka_conn_err;
use s3lite_kafka::KafkaConfig;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kafka_producer_reports_a_bootstrap_that_refuses_the_connection() {
    let config = KafkaConfig::new(vec!["127.0.0.1:1".into()]);

    let failure = connect_producer(&config).err().unwrap();

    assert!(failure.offline, "a refused bootstrap is an offline target: {}", failure.error);
    assert!(is_kafka_conn_err(&failure.error), "unexpected connect failure: {}", failure.error);
}
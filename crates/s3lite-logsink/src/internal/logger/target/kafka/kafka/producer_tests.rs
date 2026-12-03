//! The producer adapters of the kafka sink against the in-process broker of the testkit: the connect
//! entry point of the sink and the pass-through of an audit entry to the client.

use super::producer::AuditProducer;
use super::producer::connect_producer;
use s3lite_kafka::KafkaConfig;
use s3lite_kafka::KafkaError;
use s3lite_testkit::kafka_broker::BrokerSettings;
use s3lite_testkit::kafka_broker::FakeKafka;
use std::time::Duration;
use tokio::net::TcpListener;

fn settings() -> BrokerSettings {
    BrokerSettings { topics: vec![("audit".to_string(), 2)], ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_producer_of_the_sink_connects_to_a_broker_and_produces_the_entry_without_a_key() {
    let broker = FakeKafka::start(settings()).await;
    let mut config = KafkaConfig::new(vec![broker.address().to_string()]);
    config.deadline = Duration::from_secs(1);

    let producer = connect_producer(&config).expect("the broker is listening");
    producer.send_unkeyed("audit", b"{\"n\": 1}".to_vec()).await.unwrap();

    let produced = broker.produced();
    assert_eq!(produced.len(), 1, "{produced:?}");
    assert_eq!(produced[0].topic, "audit");
    assert_eq!(produced[0].key, None, "the audit sink produces unkeyed");
    assert_eq!(produced[0].value, b"{\"n\": 1}");
    assert_eq!(produced[0].codec, 0, "the sink does not compress");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_broker_that_is_not_listening_is_the_connection_error_of_the_connect() {
    let dead = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().to_string();
    let mut config = KafkaConfig::new(vec![dead]);
    config.deadline = Duration::from_millis(500);

    let error = connect_producer(&config).err().expect("nobody listens");
    let kafka = error.downcast_ref::<KafkaError>().expect("the error of the kafka client");
    assert!(kafka.is_connection(), "{kafka}");
}

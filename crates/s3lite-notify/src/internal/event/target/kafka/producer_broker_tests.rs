//! The producer adapters of the kafka target against the in-process broker of the testkit: the
//! connect entry point of the target and the pass-through of one notification to the client.

use super::connect_producer;
use s3lite_kafka::KafkaConfig;
use s3lite_testkit::kafka_broker::BrokerSettings;
use s3lite_testkit::kafka_broker::FakeKafka;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_producer_of_the_target_connects_to_a_broker_and_delivers_the_notification_with_its_key() {
    let settings = BrokerSettings { topics: vec![("objects".to_string(), 1)], ..Default::default() };
    let broker = FakeKafka::start(settings).await;
    let mut config = KafkaConfig::new(vec![broker.address().to_string()]);
    config.deadline = Duration::from_secs(1);

    let producer = connect_producer(&config).ok().expect("the broker is listening");
    producer.deliver("objects", b"site/objects/a.txt".as_slice(), b"{\"n\": 1}".to_vec()).unwrap();

    let produced = broker.produced();
    assert_eq!(produced.len(), 1, "{produced:?}");
    assert_eq!(produced[0].topic, "objects");
    assert_eq!(produced[0].key.as_deref(), Some("site/objects/a.txt".as_bytes()), "the notification keeps the object as its key");
    assert_eq!(produced[0].value, b"{\"n\": 1}");
}

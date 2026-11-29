use super::*;
use rskafka::client::error::Error;
use std::collections::VecDeque;
use std::future::ready;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::Mutex as SyncMutex;

enum BrokerCall {
    List(WireResult<Vec<Topic>>),
    Partition { id: i32, result: WireResult<()> },
    Produce { id: i32, key: Option<&'static [u8]>, value: &'static [u8], result: WireResult<Vec<i64>> },
}

#[derive(Clone)]
struct ScriptedBroker(Arc<SyncMutex<VecDeque<BrokerCall>>>);

impl ScriptedBroker {
    fn new(calls: impl Into<VecDeque<BrokerCall>>) -> Self {
        Self(Arc::new(SyncMutex::new(calls.into())))
    }

    fn next_call(&self) -> BrokerCall {
        self.0.lock().unwrap().pop_front().expect("expected a broker call")
    }

    fn assert_finished(&self) {
        assert!(self.0.lock().unwrap().is_empty());
    }
}

struct ScriptedPartition {
    broker: ScriptedBroker,
    id: i32,
}

impl ScriptedBroker {
    async fn list_topics(&self) -> WireResult<Vec<Topic>> {
        let BrokerCall::List(result) = self.next_call() else { panic!("expected topic metadata") };
        result
    }

    async fn partition_client(&self, topic: String, id: i32, handling: UnknownTopicHandling) -> WireResult<ScriptedPartition> {
        let BrokerCall::Partition { id: expected, result } = self.next_call() else { panic!("expected a partition client") };
        assert_eq!(topic, "events");
        assert_eq!(id, expected);
        assert_eq!(handling, UnknownTopicHandling::Retry);
        result?;
        Ok(ScriptedPartition { broker: self.clone(), id })
    }

    async fn produce(client: &ScriptedPartition, records: Vec<Record>, compression: WireCompression) -> WireResult<Vec<i64>> {
        let BrokerCall::Produce { id, key, value, result } = client.broker.next_call() else { panic!("expected a message") };
        assert_eq!(client.id, id);
        assert_eq!(compression, WireCompression::Zstd);
        let [entry]: [Record; 1] = records.try_into().expect("one message");
        assert_eq!(entry.key.as_deref(), key);
        assert_eq!(entry.value.as_deref(), Some(value));
        assert_eq!(entry.timestamp, fixed_time());
        assert!(entry.headers.is_empty());
        result
    }
}

fn fixed_time() -> DateTime<Utc> {
    DateTime::from_timestamp(1_700_000_000, 123_000_000).unwrap()
}

#[derive(Default)]
struct FixedHasher;

impl Hasher for FixedHasher {
    fn finish(&self) -> u64 {
        5
    }

    fn write(&mut self, _: &[u8]) {}
}

fn config() -> KafkaConfig {
    KafkaConfig {
        compression: Compression::Zstd,
        ..KafkaConfig::new(vec!["broker.invalid:9092".into()])
    }
}

fn topics() -> Vec<Topic> {
    vec![Topic { name: "empty".into(), partitions: [].into() }, Topic { name: "events".into(), partitions: [13, 5, 9].into() }]
}

async fn connect(
    cfg: &KafkaConfig,
    configure_tls: fn(&TlsSettings) -> Result<Arc<rustls::ClientConfig>>,
    bootstrap: WireResult<ScriptedBroker>,
) -> Result<Producer> {
    Producer::connect_with(
        cfg,
        configure_tls,
        |_| ready(bootstrap),
        BrokerCalls { list: ScriptedBroker::list_topics, partition: ScriptedBroker::partition_client, produce: ScriptedBroker::produce },
        fixed_time,
        BuildHasherDefault::<FixedHasher>::default,
    )
    .await
}

#[tokio::test]
async fn the_public_connector_rejects_an_empty_bootstrap_list() {
    let result = Producer::connect(&KafkaConfig::new(Vec::new())).await;
    let Err(error) = result else {
        panic!("a bootstrap broker is required");
    };
    assert_eq!(error.to_string(), "kafka: no broker address found");
    assert!(!error.is_connection());
}

#[tokio::test]
async fn a_disconnection_during_bootstrap_metadata_is_a_connection_error() {
    use rskafka::client::error::RequestError;
    use std::io;

    let reset = io::Error::from(io::ErrorKind::ConnectionReset);
    let broker_error = Error::Connection(rskafka::ConnectionError::Metadata(RequestError::IO(reset)));
    let result = connect(&config(), tls::client_config, Err(broker_error)).await;
    let Err(error) = result else {
        panic!("the broker closed its metadata connection");
    };
    assert!(error.is_connection());
    assert!(matches!(
        error,
        KafkaError::Client(Error::Connection(rskafka::ConnectionError::Metadata(RequestError::IO(reset))))
            if reset.kind() == io::ErrorKind::ConnectionReset
    ));
}

#[test]
fn configured_compression_and_sasl_are_mapped_to_the_wire_types() {
    for (setting, expected) in [
        (Compression::None, WireCompression::NoCompression),
        (Compression::Gzip, WireCompression::Gzip),
        (Compression::Snappy, WireCompression::Snappy),
        (Compression::Lz4, WireCompression::Lz4),
        (Compression::Zstd, WireCompression::Zstd),
    ] {
        assert_eq!(wire_compression(setting), expected);
    }
    for mechanism in [SaslMechanism::Plain, SaslMechanism::ScramSha256, SaslMechanism::ScramSha512] {
        let sasl = SaslConfig { mechanism, username: "producer".into(), password: "test-pass".into() };
        let cred = match (mechanism, wire_sasl(&sasl)) {
            (SaslMechanism::Plain, WireSasl::Plain(cred))
            | (SaslMechanism::ScramSha256, WireSasl::ScramSha256(cred))
            | (SaslMechanism::ScramSha512, WireSasl::ScramSha512(cred)) => cred,
            _ => panic!("wrong SASL mechanism for {mechanism:?}"),
        };
        assert_eq!(cred.username, sasl.username);
        assert_eq!(cred.password, sasl.password);
    }
}

#[tokio::test]
async fn tls_setup_and_bootstrap_errors_reach_the_caller() {
    let mut cfg = config();
    cfg.tls = Some(TlsSettings { root_cas_pem: Some(Vec::new()), ..Default::default() });
    cfg.sasl = Some(SaslConfig { mechanism: SaslMechanism::ScramSha256, username: "producer".into(), password: "test-pass".into() });

    let result = connect(&KafkaConfig::new(Vec::new()), tls::client_config, Err(Error::Timeout)).await;
    assert!(matches!(result, Err(KafkaError::Config(message)) if message == "no broker address found"));

    let result = connect(&cfg, tls::client_config, Err(Error::Timeout)).await;
    assert!(matches!(result, Err(KafkaError::Client(Error::Timeout))));

    let result = connect(
        &cfg,
        |_| Err(KafkaError::Tls("invalid client identity".into())),
        Err(Error::Timeout),
    )
    .await;
    assert!(matches!(result, Err(KafkaError::Tls(message)) if message == "invalid client identity"));
}

#[tokio::test]
async fn keyed_and_unkeyed_messages_use_ordered_cached_partitions() {
    let broker = ScriptedBroker::new([
        BrokerCall::List(Ok(topics())),
        BrokerCall::Partition { id: 5, result: Ok(()) },
        BrokerCall::Partition { id: 9, result: Ok(()) },
        BrokerCall::Partition { id: 13, result: Ok(()) },
        BrokerCall::Produce { id: 9, key: Some(b"key"), value: b"keyed", result: Ok(vec![1]) },
        BrokerCall::Produce { id: 13, key: None, value: b"unkeyed", result: Ok(vec![2]) },
        BrokerCall::Produce { id: 9, key: Some(b"key"), value: b"again", result: Ok(vec![3]) },
    ]);
    let producer = connect(&config(), tls::client_config, Ok(broker.clone())).await.unwrap();

    producer.send("events", b"key", b"keyed".to_vec()).await.unwrap();
    producer.send_unkeyed("events", b"unkeyed".to_vec()).await.unwrap();
    producer.send("events", b"key", b"again".to_vec()).await.unwrap();
    broker.assert_finished();
}

#[tokio::test]
async fn failed_metadata_and_partial_client_creation_can_be_retried() {
    let broker = ScriptedBroker::new([
        BrokerCall::List(Err(Error::Timeout)),
        BrokerCall::List(Ok(topics())),
        BrokerCall::Partition { id: 5, result: Ok(()) },
        BrokerCall::Partition { id: 9, result: Err(Error::Timeout) },
        BrokerCall::List(Ok(topics())),
        BrokerCall::Partition { id: 5, result: Ok(()) },
        BrokerCall::Partition { id: 9, result: Ok(()) },
        BrokerCall::Partition { id: 13, result: Ok(()) },
        BrokerCall::Produce { id: 9, key: Some(b"key"), value: b"first", result: Err(Error::Timeout) },
        BrokerCall::Produce { id: 9, key: Some(b"key"), value: b"retry", result: Ok(vec![4]) },
    ]);
    let producer = connect(&config(), tls::client_config, Ok(broker.clone())).await.unwrap();

    for _ in 0..3 {
        let error = producer.send("events", b"key", b"first".to_vec()).await.unwrap_err();
        assert!(matches!(error, KafkaError::Client(Error::Timeout)));
    }
    producer.send("events", b"key", b"retry".to_vec()).await.unwrap();
    broker.assert_finished();
}

#[tokio::test]
async fn missing_and_empty_topics_return_their_names_without_producing() {
    let broker = ScriptedBroker::new([BrokerCall::List(Ok(topics())), BrokerCall::List(Ok(topics()))]);
    let producer = connect(&config(), tls::client_config, Ok(broker.clone())).await.unwrap();

    let error = producer.send("missing", b"key", Vec::new()).await.unwrap_err();
    assert!(matches!(error, KafkaError::NoPartitions(topic) if topic == "missing"));
    let error = producer.send_unkeyed("empty", Vec::new()).await.unwrap_err();
    assert_eq!(error.to_string(), "kafka: topic \"empty\" has no partitions");
    broker.assert_finished();
}

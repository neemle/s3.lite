//! The producer: bootstrap, per-topic partition clients and keyed produce.
use crate::config::{Compression, KafkaConfig, SaslConfig, SaslMechanism};
use crate::partitioner::hash_partition;
use crate::{tls, KafkaError, Result};
use rskafka::client::partition::{Compression as WireCompression, PartitionClient, UnknownTopicHandling};
use rskafka::client::{Client, ClientBuilder, Credentials, SaslConfig as WireSasl};
use rskafka::record::Record;
use rskafka::BackoffConfig;
use std::collections::hash_map::RandomState;
use std::collections::{BTreeMap, HashMap};
use std::hash::BuildHasher as _;
use std::num::NonZeroUsize;
use std::sync::Arc;
use tokio::sync::Mutex;

/// The partition clients of one topic, ordered by partition id; a topic without partitions has no such object.
struct TopicPartitions {
    clients: Vec<PartitionClient>,
    count: NonZeroUsize,
}

impl TopicPartitions {
    fn new(topic: &str, clients: Vec<PartitionClient>) -> Result<TopicPartitions> {
        let count = NonZeroUsize::new(clients.len()).ok_or_else(|| KafkaError::NoPartitions(topic.to_string()))?;
        Ok(TopicPartitions { clients, count })
    }

    /// The partition a message with `key` goes to, like sarama's hash partitioner picks it.
    fn for_key(&self, key: &[u8]) -> &PartitionClient {
        &self.clients[hash_partition(key, self.count)]
    }

    /// A partition for a message without a key, like sarama's random partitioner picks it.
    fn any(&self) -> &PartitionClient {
        &self.clients[RandomState::new().hash_one(()) as usize % self.count]
    }
}

pub struct Producer {
    client: Client,
    compression: WireCompression,
    topics: Mutex<HashMap<String, Arc<TopicPartitions>>>,
}

fn wire_sasl(sasl: &SaslConfig) -> WireSasl {
    let creds = Credentials::new(sasl.username.clone(), sasl.password.clone());
    match sasl.mechanism {
        SaslMechanism::Plain => WireSasl::Plain(creds),
        SaslMechanism::ScramSha256 => WireSasl::ScramSha256(creds),
        SaslMechanism::ScramSha512 => WireSasl::ScramSha512(creds),
    }
}

fn wire_compression(compression: Compression) -> WireCompression {
    match compression {
        Compression::None => WireCompression::NoCompression,
        Compression::Gzip => WireCompression::Gzip,
        Compression::Snappy => WireCompression::Snappy,
        Compression::Lz4 => WireCompression::Lz4,
        Compression::Zstd => WireCompression::Zstd,
    }
}

/// The largest frame a broker may announce; a longer one is refused instead of being buffered (the length is the
/// server's claim, rskafka's default is 100 MiB).
pub const MAX_RESPONSE_LEN: usize = 32 << 20;

fn builder(config: &KafkaConfig) -> Result<ClientBuilder> {
    let backoff = BackoffConfig { deadline: Some(config.deadline), ..Default::default() };
    let mut builder = ClientBuilder::new(config.brokers.clone()).backoff_config(backoff).max_message_size(MAX_RESPONSE_LEN);
    if let Some(tls_settings) = &config.tls {
        builder = builder.tls_config(tls::client_config(tls_settings)?);
    }
    if let Some(sasl_config) = &config.sasl {
        builder = builder.sasl_config(wire_sasl(sasl_config));
    }
    Ok(builder)
}

fn record(key: Option<Vec<u8>>, value: Vec<u8>) -> Record {
    Record { key, value: Some(value), headers: BTreeMap::new(), timestamp: chrono::Utc::now() }
}

impl Producer {
    /// Connects to the bootstrap brokers (the metadata of the cluster is fetched once).
    pub async fn connect(cfg: &KafkaConfig) -> Result<Producer> {
        if cfg.brokers.is_empty() {
            return Err(KafkaError::Config("no broker address found".to_string()));
        }
        let client = builder(cfg)?.build().await?;
        Ok(Producer { client, compression: wire_compression(cfg.compression), topics: Mutex::new(HashMap::new()) })
    }

    async fn partitions(&self, topic: &str) -> Result<Arc<TopicPartitions>> {
        let mut topics = self.topics.lock().await;
        if let Some(partitions) = topics.get(topic) {
            return Ok(partitions.clone());
        }
        let all = self.client.list_topics().await?;
        let ids = all.into_iter().find(|candidate| candidate.name == topic).map(|found| found.partitions).unwrap_or_default();
        let mut clients = Vec::with_capacity(ids.len());
        for id in ids {
            clients.push(self.client.partition_client(topic, id, UnknownTopicHandling::Retry).await?);
        }
        let partitions = Arc::new(TopicPartitions::new(topic, clients)?);
        topics.insert(topic.to_string(), partitions.clone());
        Ok(partitions)
    }

    /// Produces one message; the partition is chosen from `key` like sarama's hash partitioner does.
    pub async fn send(&self, topic: &str, key: &[u8], value: Vec<u8>) -> Result<()> {
        let partitions = self.partitions(topic).await?;
        partitions.for_key(key).produce(vec![record(Some(key.to_vec()), value)], self.compression).await?;
        Ok(())
    }

    /// Produces a message without a key; the partition is picked at random like sarama's random partitioner does.
    pub async fn send_unkeyed(&self, topic: &str, value: Vec<u8>) -> Result<()> {
        let partitions = self.partitions(topic).await?;
        partitions.any().produce(vec![record(None, value)], self.compression).await?;
        Ok(())
    }
}

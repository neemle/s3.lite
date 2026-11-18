//! The producer: bootstrap, per-topic partition clients and keyed produce.
use crate::config::{Compression, KafkaConfig, SaslConfig, SaslMechanism};
use crate::{hash_partition, tls, KafkaError, Result};
use rskafka::client::partition::{Compression as WireCompression, PartitionClient, UnknownTopicHandling};
use rskafka::client::{Client, ClientBuilder, Credentials, SaslConfig as WireSasl};
use rskafka::record::Record;
use rskafka::{chrono, BackoffConfig};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use tokio::sync::Mutex;

/// The partition clients of one topic, ordered by partition id.
type TopicPartitions = Arc<Vec<Arc<PartitionClient>>>;

pub struct Producer {
    client: Client,
    compression: WireCompression,
    topics: Mutex<HashMap<String, TopicPartitions>>,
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

    async fn partitions(&self, topic: &str) -> Result<TopicPartitions> {
        let mut topics = self.topics.lock().await;
        if let Some(partitions) = topics.get(topic) {
            return Ok(partitions.clone());
        }
        let all = self.client.list_topics().await?;
        let ids = all.into_iter().find(|candidate| candidate.name == topic).map(|found| found.partitions).unwrap_or_default();
        let mut clients = Vec::with_capacity(ids.len());
        for id in ids {
            clients.push(Arc::new(self.client.partition_client(topic, id, UnknownTopicHandling::Retry).await?));
        }
        if clients.is_empty() {
            return Err(KafkaError::NoPartitions(topic.to_string()));
        }
        let clients = Arc::new(clients);
        topics.insert(topic.to_string(), clients.clone());
        Ok(clients)
    }

    /// Produces one message; the partition is chosen from `key` like sarama's hash partitioner does.
    pub async fn send(&self, topic: &str, key: &[u8], value: Vec<u8>) -> Result<()> {
        let parts = self.partitions(topic).await?;
        let part = &parts[hash_partition(key, parts.len())];
        part.produce(vec![record(Some(key.to_vec()), value)], self.compression).await?;
        Ok(())
    }

    /// Produces a message without a key; the partition is picked at random like sarama's random partitioner does.
    pub async fn send_unkeyed(&self, topic: &str, value: Vec<u8>) -> Result<()> {
        let parts = self.partitions(topic).await?;
        let part = &parts[random_index(parts.len())];
        part.produce(vec![record(None, value)], self.compression).await?;
        Ok(())
    }
}

// the clock's nanoseconds spread key-less messages well enough
fn random_index(n: usize) -> usize {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|elapsed| elapsed.subsec_nanos()).unwrap_or(0);
    nanos as usize % n
}

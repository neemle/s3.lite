//! The producer: bootstrap, per-topic partition clients and keyed produce.
use crate::config::{Compression, KafkaConfig, SaslConfig, SaslMechanism, TlsSettings};
use crate::partitioner::hash_partition;
use crate::{tls, KafkaError, Result};
use chrono::{DateTime, Utc};
use rskafka::client::error::Result as WireResult;
use rskafka::client::partition::{Compression as WireCompression, PartitionClient, UnknownTopicHandling};
use rskafka::client::{Client, ClientBuilder, Credentials, SaslConfig as WireSasl};
use rskafka::record::Record;
use rskafka::topic::Topic;
use rskafka::BackoffConfig;
use std::collections::hash_map::RandomState;
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::hash::BuildHasher;
use std::num::NonZeroUsize;
use std::pin::Pin;
use std::sync::Arc;
use tokio::sync::Mutex;

/// The partition clients of one topic, ordered by partition id; a topic without partitions has no such object.
struct TopicPartitions<P> {
    clients: Vec<P>,
    count: NonZeroUsize,
}

impl<P> TopicPartitions<P> {
    fn new(topic: &str, clients: Vec<P>) -> Result<Self> {
        let count = NonZeroUsize::new(clients.len()).ok_or_else(|| KafkaError::NoPartitions(topic.to_string()))?;
        Ok(TopicPartitions { clients, count })
    }

    /// The partition a message with `key` goes to, like sarama's hash partitioner picks it.
    fn for_key(&self, key: &[u8]) -> &P {
        &self.clients[hash_partition(key, self.count)]
    }

    /// A partition for a message without a key, like sarama's random partitioner picks it.
    fn any(&self, hash: impl BuildHasher) -> &P {
        &self.clients[hash.hash_one(()) as usize % self.count]
    }
}

pub struct Producer(Box<dyn SendRecords>);

type SendResult<'a> = Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>>;

trait SendRecords: Send + Sync {
    fn send<'a>(&'a self, topic: &'a str, key: Option<&'a [u8]>, value: Vec<u8>) -> SendResult<'a>;
}

/// Binds borrowing async client functions without boxing each broker operation or changing its return type.
trait Call<Args> {
    type Output;
    fn call(&self, args: Args) -> impl Future<Output = Self::Output> + Send;
}

macro_rules! call {
    ($($ty:ident $arg:ident),+) => {
        impl<F, Fut, $($ty),+> Call<($($ty,)+)> for F
        where
            F: Fn($($ty),+) -> Fut,
            Fut: Future + Send,
        {
            type Output = Fut::Output;

            fn call(&self, ($($arg,)+): ($($ty,)+)) -> impl Future<Output = Self::Output> + Send {
                self($($arg),+)
            }
        }
    };
}

call!(A a);
call!(A a, B b, C c);
call!(A a, B b, C c, D d);

struct BrokerCalls<L, P, S> {
    list: L,
    partition: P,
    produce: S,
}

trait BrokerOperations<C>: Send + Sync {
    type Partition: Send + Sync;

    fn list(&self, client: &C) -> impl Future<Output = WireResult<Vec<Topic>>> + Send;
    fn partition(&self, client: &C, topic: String, id: i32) -> impl Future<Output = WireResult<Self::Partition>> + Send;
    fn produce(&self, client: &Self::Partition, records: Vec<Record>, compression: WireCompression) -> impl Future<Output = WireResult<Vec<i64>>> + Send;
}

impl<C, P, List, Partition, Produce> BrokerOperations<C> for BrokerCalls<List, Partition, Produce>
where
    P: Send + Sync,
    List: for<'a> Call<(&'a C,), Output = WireResult<Vec<Topic>>> + Send + Sync,
    Partition: for<'a> Call<(&'a C, String, i32, UnknownTopicHandling), Output = WireResult<P>> + Send + Sync,
    Produce: for<'a> Call<(&'a P, Vec<Record>, WireCompression), Output = WireResult<Vec<i64>>> + Send + Sync,
{
    type Partition = P;

    fn list(&self, client: &C) -> impl Future<Output = WireResult<Vec<Topic>>> + Send {
        self.list.call((client,))
    }

    fn partition(&self, client: &C, topic: String, id: i32) -> impl Future<Output = WireResult<Self::Partition>> + Send {
        self.partition.call((client, topic, id, UnknownTopicHandling::Retry))
    }

    fn produce(&self, client: &Self::Partition, records: Vec<Record>, compression: WireCompression) -> impl Future<Output = WireResult<Vec<i64>>> + Send {
        self.produce.call((client, records, compression))
    }
}

struct ProducerCore<C, O: BrokerOperations<C>, H> {
    client: C,
    operations: O,
    topics: Mutex<HashMap<String, Arc<TopicPartitions<O::Partition>>>>,
    settings: MessageSettings<H>,
}

struct MessageSettings<H> {
    compression: WireCompression,
    clock: fn() -> DateTime<Utc>,
    random: fn() -> H,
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

fn builder(config: &KafkaConfig, configure_tls: fn(&TlsSettings) -> Result<Arc<rustls::ClientConfig>>) -> Result<ClientBuilder> {
    let backoff = BackoffConfig { deadline: Some(config.deadline), ..Default::default() };
    let mut builder = ClientBuilder::new(config.brokers.clone()).backoff_config(backoff).max_message_size(MAX_RESPONSE_LEN);
    if let Some(tls_settings) = &config.tls {
        builder = builder.tls_config(configure_tls(tls_settings)?);
    }
    if let Some(sasl_config) = &config.sasl {
        builder = builder.sasl_config(wire_sasl(sasl_config));
    }
    Ok(builder)
}

fn record(key: Option<Vec<u8>>, value: Vec<u8>, timestamp: DateTime<Utc>) -> Record {
    Record { key, value: Some(value), headers: BTreeMap::new(), timestamp }
}

impl Producer {
    /// Connects to the bootstrap brokers (the metadata of the cluster is fetched once).
    pub async fn connect(cfg: &KafkaConfig) -> Result<Producer> {
        Self::connect_with(
            cfg,
            tls::client_config,
            ClientBuilder::build,
            BrokerCalls { list: Client::list_topics, partition: Client::partition_client, produce: PartitionClient::produce },
            Utc::now,
            RandomState::new,
        )
        .await
    }

    /// Produces one message; the partition is chosen from `key` like sarama's hash partitioner does.
    pub async fn send(&self, topic: &str, key: &[u8], value: Vec<u8>) -> Result<()> {
        self.0.send(topic, Some(key), value).await
    }

    /// Produces a message without a key; the partition is picked at random like sarama's random partitioner does.
    pub async fn send_unkeyed(&self, topic: &str, value: Vec<u8>) -> Result<()> {
        self.0.send(topic, None, value).await
    }

    async fn connect_with<C, O, H, F>(
        cfg: &KafkaConfig,
        configure_tls: fn(&TlsSettings) -> Result<Arc<rustls::ClientConfig>>,
        build: impl FnOnce(ClientBuilder) -> F,
        operations: O,
        clock: fn() -> DateTime<Utc>,
        random: fn() -> H,
    ) -> Result<Self>
    where
        C: Send + Sync + 'static,
        O: BrokerOperations<C> + 'static,
        H: BuildHasher + 'static,
        F: Future<Output = WireResult<C>>,
    {
        if cfg.brokers.is_empty() {
            return Err(KafkaError::Config("no broker address found".to_string()));
        }
        let client = build(builder(cfg, configure_tls)?).await?;
        let settings = MessageSettings { compression: wire_compression(cfg.compression), clock, random };
        Ok(Self(Box::new(ProducerCore { client, operations, settings, topics: Mutex::default() })))
    }
}

impl<C: Sync, O: BrokerOperations<C>, H> ProducerCore<C, O, H> {
    async fn partitions(&self, topic: &str) -> Result<Arc<TopicPartitions<O::Partition>>> {
        let mut topics = self.topics.lock().await;
        if let Some(partitions) = topics.get(topic) {
            return Ok(partitions.clone());
        }
        let all = self.operations.list(&self.client).await?;
        let ids = all.into_iter().find(|candidate| candidate.name == topic).map(|found| found.partitions).unwrap_or_default();
        let mut clients = Vec::with_capacity(ids.len());
        for id in ids {
            clients.push(self.operations.partition(&self.client, topic.to_string(), id).await?);
        }
        let partitions = Arc::new(TopicPartitions::new(topic, clients)?);
        topics.insert(topic.to_string(), partitions.clone());
        Ok(partitions)
    }

    async fn send_one(&self, topic: &str, key: Option<&[u8]>, value: Vec<u8>) -> Result<()>
    where
        H: BuildHasher,
    {
        let partitions = self.partitions(topic).await?;
        let partition = match key {
            Some(key) => partitions.for_key(key),
            None => partitions.any((self.settings.random)()),
        };
        let entry = record(key.map(<[u8]>::to_vec), value, (self.settings.clock)());
        self.operations.produce(partition, vec![entry], self.settings.compression).await?;
        Ok(())
    }
}

impl<C: Send + Sync, O: BrokerOperations<C>, H: BuildHasher> SendRecords for ProducerCore<C, O, H> {
    fn send<'a>(&'a self, topic: &'a str, key: Option<&'a [u8]>, value: Vec<u8>) -> SendResult<'a> {
        Box::pin(self.send_one(topic, key, value))
    }
}

#[cfg(test)]
mod strict_unit_tests;

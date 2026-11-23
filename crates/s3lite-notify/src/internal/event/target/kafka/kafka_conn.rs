use crate::pkg::net as xnet;
use s3lite_kafka as sk;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use std::path::Path;
use s3lite_logger::internal::store::Store;
use s3lite_ctx::Ctx;
use crate::internal::event::target::format::log_message;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::existing_only;
use std::sync::Arc;
use crate::internal::{event, logger, once, store};
use crate::internal::event::target::kafka::kafka_args::KafkaArgs;
use crate::internal::event::target::kafka::kafka_target::KafkaTarget;

// xnet "pkg/net"


// The producer is `s3lite-kafka` (rskafka); the target traits are blocking, so the async calls are bridged with block_on.
pub(super) fn kafka_block<F: std::future::Future>(f: F) -> F::Output {
    s3lite_rt::block_on(f)
}

// The Kafka version setting is only validated: the producer negotiates the protocol versions with the broker.
pub fn parse_kafka_version(text: &str) -> Result<()> {
    let parts: Vec<&str> = text.split('.').collect();
    if (parts.len() != 3 && parts.len() != 4) || parts.iter().any(|part| part.is_empty() || !part.chars().all(|character| character.is_ascii_digit())) {
        return Err(anyhow!("invalid version `{text}`"));
    }
    Ok(())
}

// the settings of the producer: SASL, TLS and compression from the target arguments
pub(super) fn producer_config(args: &KafkaArgs) -> sk::KafkaConfig {
    let mut config = sk::KafkaConfig::new(args.brokers.iter().map(s3lite_kernel::domain::kernel::net::Host::string).collect());
    if args.sasl.enable {
        config.sasl = Some(sk::SaslConfig {
            mechanism: sk::SaslMechanism::from_setting(&args.sasl.mechanism),
            username: args.sasl.user.clone(),
            password: args.sasl.password.clone(),
        });
    }
    if args.tls.enable {
        config.tls = Some(sk::TlsSettings {
            skip_verify: args.tls.skip_verify,
            root_cas_pem: args.tls.root_c_as.clone(),
            client_cert_file: args.tls.client_tls_cert.clone(),
            client_key_file: args.tls.client_tls_key.clone(),
        });
    }
    config.compression = sk::Compression::from_setting(&args.producer.compression).unwrap_or_default();
    config.deadline = Duration::from_secs(5);
    config
}

// NewKafkaTarget - creates new Kafka target.
pub fn new_kafka_target(id: &str, args: KafkaArgs, logger_once: logger::LogOnce) -> Result<Arc<KafkaTarget>> {
    let queue_store = open_kafka_queue_store(id, &args)?;
    let batch = new_kafka_batch(&args, &queue_store, &logger_once);

    let quit_ch = tokio_util::sync::CancellationToken::new();
    let target = Arc::new(KafkaTarget {
        init_once: Default::default(),
        id: event::TargetID { id: id.to_string(), name: "kafka".to_string() },
        args,
        producer: std::sync::Mutex::new(None),
        store: queue_store,
        batch,
        logger_once,
        quit_ch,
    });
    if target.store.is_some() {
        store::stream_items(target.store.clone().unwrap(), target.clone(), target.quit_ch.clone(), target.logger_once.clone());
    }

    Ok(target)
}

// The queue store of the target; None when no queue dir is configured.
fn open_kafka_queue_store(id: &str, args: &KafkaArgs) -> Result<Option<Arc<dyn store::Store<event::Event>>>> {
    if args.queue_dir.is_empty() {
        return Ok(None);
    }
    let queue_dir = Path::new(&args.queue_dir).join(format!("{}{}{}", STORE_PREFIX, "-kafka-", id));
    let qs = store::new_queue_store::<event::Event>(&queue_dir.to_string_lossy(), args.queue_limit, event::STORE_EXTENSION);
    if let Err(error) = qs.open() {
        return Err(anyhow!("unable to initialize the queue store of Kafka `{id}`: {error}"));
    }
    Ok(Some(Arc::new(qs)))
}

// The batch that groups queued events; only used with a queue store and a batch size above one.
fn new_kafka_batch(
    args: &KafkaArgs,
    queue_store: &Option<Arc<dyn store::Store<event::Event>>>,
    logger_once: &logger::LogOnce,
) -> Option<Arc<store::Batch<event::Event>>> {
    if queue_store.is_none() || args.batch_size <= 1 {
        return None;
    }
    Some(store::new_batch::<event::Event>(store::BatchConfig {
        limit: args.batch_size,
        log: Some(logger_once.clone()),
        store: queue_store.clone(),
        commit_timeout: args.batch_commit_timeout,
    }))
}

// A produce error that means the broker is (still) unavailable is an offline target.
pub(super) fn offline_if_kafka_conn(error: Error) -> Error {
    if is_kafka_conn_err(&error) { store::StoreError::NotConnected.into() } else { error }
}

// isKafkaConnErr - a produce error that means the broker is (still) unavailable.
pub fn is_kafka_conn_err(err: &Error) -> bool {
    let text = err.to_string();
    text.contains("LeaderNotAvailable") || text.contains("Connection error") || text.contains("Retry exceeded deadline")
}

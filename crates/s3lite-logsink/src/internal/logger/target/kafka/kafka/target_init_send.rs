use s3lite_kernel::domain::kernel::vendor_ident::Ident;
use crate::pkg::net as xnet;
use crate::internal::logger::target::loggertypes as types;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use crossbeam_channel::Receiver;
use serde_json::Value;
use tokio_util::sync::CancellationToken;
use tokio_util::task::task_tracker::TaskTrackerToken;
use crate::internal::store;
use s3lite_logger::internal::store::Store;
use s3lite_ctx::Ctx;
use anyhow::anyhow;
use std::time::Duration;
use std::path::Path;
use crate::internal::logger::target::stored::existing_only;
use crate::internal::logger::target::kafka::kafka::constants::{KAFKA_LOGGER_EXTENSION, STATUS_OFFLINE, STATUS_ONLINE};
use crate::internal::logger::target::kafka::kafka::Target;

/// The name of the audit target.
pub(crate) const NAME: &str = "s3lite-kafka-audit";

/// The directory of the audit target's queue: it follows the vendor name, because it holds stored entries.
pub(crate) static QUEUE_DIR_NAME: Ident = Ident::name("-kafka-audit");

impl Target {
pub fn validate(&self) -> Result<()> {
        if self.kconfig.brokers.is_empty() {
            return Err(anyhow!("no broker address found"));
        }
        self.kconfig.brokers.iter().try_for_each(|broker| xnet::parse_host(&broker.string()).map(|_host| ()))
    }

// Name returns the name of the target
    pub fn name(&self) -> String {
        NAME.to_string()
    }

// Endpoint - return kafka target
    pub fn endpoint(&self) -> String {
        "kafka".to_string()
    }

// String - kafka string
    pub fn string(&self) -> String {
        "kafka".to_string()
    }

// Stats returns the target statistics.
    pub fn stats(&self) -> types::TargetStats {
        let queue_length = {
            let guard = self.log_ch.read();
            match &*guard {
                Some((_, receiver)) => receiver.len(),
                None => 0,
            }
        };

        types::TargetStats {
            total_messages: self.total_messages.load(Ordering::SeqCst),
            failed_messages: self.failed_messages.load(Ordering::SeqCst),
            queue_length: queue_length as isize,
        }
    }

// Init initialize kafka target
    pub async fn initialize(self: &Arc<Self>, ctx: &Ctx) -> Result<()> {
        let ctx: tokio_util::sync::CancellationToken = ctx.to_token();
        if !self.kconfig.enabled {
            return Ok(());
        }
        self.validate()?;
        if self.kconfig.queue_dir != "" {
            let me = self.clone();
            self.init_queue_store_once.do_with_context(ctx, move |context| async move { me.init_queue_store(context).await }).await?;
            let me = self.clone();
            return self.init_kafka_once.execute(move || me.init());
        }
        // (through the once: a send that runs after Cancel must find the producer gone, not dial a new one)
        self.init_kafka_once.execute(|| self.init())?;
        // Keep the receiver and track the worker before scheduling it so cancel can wait for it.
        let worker = self.track_logger_worker();
        let me = self.clone();
        tokio::task::spawn_blocking(move || me.drain_logger(worker));
        Ok(())
    }

pub(crate) async fn init_queue_store(self: &Arc<Self>, ctx: CancellationToken) -> Result<()> {
        let queue_dir = Path::new(&self.kconfig.queue_dir).join(QUEUE_DIR_NAME.text()).to_string_lossy().to_string();
        let queue_store = Arc::new(store::new_queue_store::<Value>(&queue_dir, self.kconfig.queue_size as u64, KAFKA_LOGGER_EXTENSION));
        if let Err(error) = queue_store.open() {
            return Err(anyhow!("unable to initialize the queue store of {} webhook: {}", self.name(), error));
        }
        // ctx, cancel := context.WithCancel(ctx)
        let ctx = ctx.child_token();
        *self.store.write() = Some(queue_store.clone());
        *self.store_ctx_cancel.lock() = Some(ctx.clone());
        store::stream_items(queue_store as Arc<dyn store::Store<Value>>, self.clone(), ctx, self.store_log_once());
        Ok(())
    }

// storeLogOnce adapts the configured log-once callback to what the queue store streams errors into.
    pub(super) fn store_log_once(&self) -> crate::internal::logger::LogOnce {
        let f = self.kconfig.log_once.clone();
        Arc::new(move |context, error, id, _| {
            if let Some((f, error)) = f.as_ref().zip(error) {
                f(context.to_token(), error, id);
            }
        })
    }

// Blocking worker; run it via spawn_blocking.
    pub fn start_kafka_logger(self: &Arc<Self>) {
        self.drain_logger(self.track_logger_worker());
    }

    fn track_logger_worker(&self) -> Option<(Receiver<Value>, TaskTrackerToken)> {
        let channel = self.log_ch.read();
        channel.as_ref().map(|(_, receiver)| (receiver.clone(), self.tracker.token()))
    }

    fn drain_logger(&self, worker: Option<(Receiver<Value>, TaskTrackerToken)>) {
        let Some((log_ch, _tracked)) = worker else { return };
        // Create a routine which sends json logs received
        // from an internal channel.
        for entry in log_ch.iter() {
            self.log_entry(entry);
        }
    }

pub fn log_entry(&self, entry: Value) {
        self.total_messages.fetch_add(1, Ordering::SeqCst);
        if let Err(error) = self.send(entry) {
            self.failed_messages.fetch_add(1, Ordering::SeqCst);
            if let Some(f) = &self.kconfig.log_once {
                f(CancellationToken::new(), &error, &self.kconfig.topic);
            }
        }
    }

pub fn send(&self, entry: Value) -> Result<()> {
        // a cancelled target has dropped its producer
        let producer = self.init_kafka_once.execute(|| self.init()).and_then(|()| self.producer.lock().clone().ok_or_else(|| anyhow!("kafka: the producer is not connected")));
        producer.and_then(|producer| {
            let result = s3lite_rt::block_on(producer.send_unkeyed(&self.kconfig.topic, entry.to_string().into_bytes()));
            self.status.store(if result.is_err() { STATUS_OFFLINE } else { STATUS_ONLINE }, Ordering::SeqCst);
            result.map_err(Error::from)
        })
    }

// the producer settings: SASL, TLS and the dial / produce deadline of the target configuration
    pub(super) fn producer_config(&self) -> s3lite_kafka::KafkaConfig {
        let k = &self.kconfig;
        let mut config = s3lite_kafka::KafkaConfig::new(k.brokers.iter().map(s3lite_kernel::domain::kernel::net::Host::string).collect());
        if k.sasl.enable {
            config.sasl = Some(s3lite_kafka::SaslConfig {
                mechanism: s3lite_kafka::SaslMechanism::from_setting(&k.sasl.mechanism),
                username: k.sasl.user.clone(),
                password: k.sasl.password.clone(),
            });
        }
        if k.tls.enable {
            config.tls = Some(s3lite_kafka::TlsSettings {
                skip_verify: k.tls.skip_verify,
                root_cas_pem: None,
                client_cert_file: k.tls.client_tls_cert.clone(),
                client_key_file: k.tls.client_tls_key.clone(),
            });
        }
        config.deadline = Duration::from_secs(10);
        config
    }

pub fn init(&self) -> Result<()> {
        if self.kconfig.version != "" {
            s3lite_kafka::validate_version(&self.kconfig.version)?;
        }
        let producer = (self.connect_producer)(&self.producer_config())?;
        *self.producer.lock() = Some(producer);
        self.status.store(STATUS_ONLINE, Ordering::SeqCst);
        Ok(())
    }

pub fn is_online(&self, _ctx: CancellationToken) -> bool {
        self.status.load(Ordering::SeqCst) == STATUS_ONLINE && self.log_ch.read().is_some()
    }

// Send log message 'e' to kafka target.
    pub fn deliver_entry(&self, ctx: CancellationToken, entry: Value) -> Result<()> {
        // Hold the queue read lock through acceptance so cancellation stops writes to either queue.
        let guard = self.log_ch.read();
        let Some((sender, _)) = &*guard else { return Ok(()) };
        if let Some(state) = self.store.read().clone() {
            // save the entry to the queue store which will be replayed to the target.
            return state.put(entry).map(|_key| ());
        }

        match sender.try_send(entry) {
            Ok(()) => {}
            Err(_) => {
                if ctx.is_cancelled() {
                    // return error only for context timedout.
                    // TODO(port): CancellationToken cannot tell DeadlineExceeded from Canceled
                    return Ok(());
                }
                // log channel is full, do not wait and return
                // an error immediately to the caller
                self.total_messages.fetch_add(1, Ordering::SeqCst);
                self.failed_messages.fetch_add(1, Ordering::SeqCst);
                return Err(anyhow!("log buffer full"));
            }
        }
        Ok(())
    }

// SendFromStore - reads the log from store and sends it to kafka.
    pub fn send_from_store(&self, key: store::Key) -> Result<()> {
        let state = self.store.read().clone().unwrap();
        existing_only(state.get_value(&key)).and_then(|stored| {
            stored.map_or(Ok(()), |audit_entry| {
                self.total_messages.fetch_add(1, Ordering::SeqCst);
                self.send(audit_entry)
                    .inspect_err(|_| {
                        self.failed_messages.fetch_add(1, Ordering::SeqCst);
                    })
                    // Delete the event from store.
                    .and_then(|()| state.delete_key(&key))
            })
        })
    }

// Cancel - cancels the target
    pub fn cancel(&self) {
        // If queuestore is configured, cancel it's context to stop the replay task.
        if let Some(cancel) = self.store_ctx_cancel.lock().as_ref() {
            cancel.cancel();
        }

        // Set logch to nil and close it.
        // This will block all Send operations,
        // and finish the existing ones.
        // All future ones will be discarded.
        {
            let mut guard = self.log_ch.write();
            // xioutil.SafeClose(h.logCh); h.logCh = nil
            *guard = None;
        }

        // The worker still needs the producer to send entries already in the queue.
        s3lite_rt::close_and_wait(&self.tracker);
        self.producer.lock().take();
    }

// Type - returns type of the target
    pub fn type_(&self) -> types::TargetType {
        types::TARGET_KAFKA
    }
}

#[cfg(test)]
#[path = "target_init_send_tests.rs"]
mod tests;

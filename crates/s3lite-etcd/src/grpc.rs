//! The gRPC backend of the etcd client: `etcd-client` (tonic) against a real cluster.
use crate::client::{KvBackend, RawEvent, RawWatch};
use anyhow::{anyhow, Result};
use etcd_client::{Certificate, Client, ConnectOptions, DeleteOptions, EventType, GetOptions, Identity, LockOptions, PutOptions, TlsOptions, WatchOptions, WatchStream};
use std::future::Future;
use std::time::Duration;

#[cfg(test)]
#[path = "grpc_tests.rs"]
mod tests;

/// TLS material of the connection, all PEM.
#[derive(Clone, Default)]
pub struct EtcdTls {
    /// The CA certificates the server certificates are checked against (empty: the system roots).
    pub ca_pem: Vec<u8>,
    /// The files of the client certificate and key for client certificate authentication (read when connecting).
    pub client_cert_file: String,
    pub client_key_file: String,
}

/// How to reach the etcd cluster.
#[derive(Clone, Default)]
pub struct EtcdConfig {
    pub endpoints: Vec<String>,
    pub dial_timeout: Duration,
    /// How long a unary call may take before it fails like an unreachable cluster (30 s when zero).
    pub call_timeout: Duration,
    pub keep_alive_time: Duration,
    pub keep_alive_timeout: Duration,
    pub username: String,
    pub password: String,
    pub tls: Option<EtcdTls>,
}

/// How long the first contact with the cluster may take (30 s when the configuration names none).
fn dial_timeout(config: &EtcdConfig) -> Duration {
    if config.dial_timeout.is_zero() { Duration::from_secs(30) } else { config.dial_timeout }
}

fn connect_options(config: &EtcdConfig) -> Result<ConnectOptions> {
    let mut options = ConnectOptions::new().with_connect_timeout(dial_timeout(config));
    if !config.keep_alive_time.is_zero() && !config.keep_alive_timeout.is_zero() {
        options = options.with_keep_alive(config.keep_alive_time, config.keep_alive_timeout);
    }
    if !config.username.is_empty() {
        options = options.with_user(config.username.clone(), config.password.clone());
    }
    if let Some(tls) = &config.tls {
        options = options.with_tls(tls_options(tls)?);
    }
    Ok(options)
}

fn tls_options(tls: &EtcdTls) -> Result<TlsOptions> {
    let mut options = TlsOptions::new();
    if !tls.ca_pem.is_empty() {
        options = options.ca_certificate(Certificate::from_pem(&tls.ca_pem));
    }
    if !tls.client_cert_file.is_empty() && !tls.client_key_file.is_empty() {
        let cert = std::fs::read(&tls.client_cert_file).map_err(|error| anyhow!("{}: {}", tls.client_cert_file, error))?;
        let key = std::fs::read(&tls.client_key_file).map_err(|error| anyhow!("{}: {}", tls.client_key_file, error))?;
        options = options.identity(Identity::from_pem(cert, key));
    }
    Ok(options)
}

/// The cluster behind gRPC channels (one per client, the sub-clients share it).
pub(crate) struct GrpcBackend {
    client: Client,
    endpoints: Vec<String>,
}

impl GrpcBackend {
    /// Connects to the cluster. The channel connects lazily, so a member is asked for its status: a cluster nobody answers
    /// for is an error here, like clientv3.New with its dial timeout.
    pub async fn connect(config: &EtcdConfig) -> Result<GrpcBackend> {
        let options = connect_options(config)?;
        Self::after_dial(config, Client::connect(&config.endpoints, Some(options))).await
    }

    async fn after_dial(
        config: &EtcdConfig,
        dial: impl Future<Output = Result<Client, etcd_client::Error>>,
    ) -> Result<Self> {
        let client = dial.await?;
        match tokio::time::timeout(dial_timeout(config), client.maintenance_client().status()).await {
            Ok(status) => {
                status?;
            }
            Err(_) => return Err(anyhow::Error::new(s3lite_ctx::CtxError::DeadlineExceeded)),
        };
        Ok(GrpcBackend { client, endpoints: config.endpoints.clone() })
    }
}

#[async_trait::async_trait]
impl KvBackend for GrpcBackend {
    fn endpoints(&self) -> Vec<String> {
        self.endpoints.clone()
    }

    async fn range(&self, key: Vec<u8>, prefix: bool, keys_only: bool) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        let mut options = GetOptions::new();
        if prefix {
            options = options.with_prefix();
        }
        if keys_only {
            options = options.with_keys_only();
        }
        let response = self.client.kv_client().get(key, Some(options)).await?;
        Ok(response.kvs().iter().map(|kv| (kv.key().to_vec(), kv.value().to_vec())).collect())
    }

    async fn put(&self, key: Vec<u8>, value: Vec<u8>, lease: i64) -> Result<()> {
        let options = (lease != 0).then(|| PutOptions::new().with_lease(lease));
        self.client.kv_client().put(key, value, options).await?;
        Ok(())
    }

    async fn delete(&self, key: Vec<u8>, prefix: bool) -> Result<()> {
        let options = prefix.then(|| DeleteOptions::new().with_prefix());
        self.client.kv_client().delete(key, options).await?;
        Ok(())
    }

    async fn grant(&self, ttl: i64) -> Result<i64> {
        let response = self.client.lease_client().grant(ttl, None).await?;
        if !response.error().is_empty() {
            return Err(anyhow!("{}", response.error()));
        }
        Ok(response.id())
    }

    async fn revoke(&self, lease: i64) -> Result<()> {
        self.client.lease_client().revoke(lease).await?;
        Ok(())
    }

    async fn keep_alive(&self, lease: i64) -> Result<()> {
        let (mut keeper, mut responses) = self.client.lease_client().keep_alive(lease).await?;
        keeper.keep_alive().await?;
        match responses.message().await? {
            Some(lease) if lease.ttl() > 0 => Ok(()),
            _ => Err(anyhow!("lease {lease} is gone")),
        }
    }

    async fn watch(&self, prefix: Vec<u8>) -> Result<Box<dyn RawWatch>> {
        let options = WatchOptions::new().with_prefix();
        let stream = self.client.watch_client().watch(prefix, Some(options)).await?;
        Ok(Box::new(GrpcWatch { stream }))
    }

    async fn lock(&self, name: Vec<u8>, lease: i64) -> Result<()> {
        self.client.lock_client().lock(name, Some(LockOptions::new().with_lease(lease))).await?;
        Ok(())
    }
}

struct GrpcWatch {
    stream: WatchStream,
}

#[async_trait::async_trait]
impl RawWatch for GrpcWatch {
    async fn next(&mut self) -> Result<Option<Vec<RawEvent>>> {
        loop {
            let Some(response) = self.stream.message().await? else {
                return Ok(None);
            };
            if response.canceled() {
                return Err(anyhow!("etcd watch canceled: {}", response.cancel_reason()));
            }
            let events: Vec<RawEvent> = response
                .events()
                .iter()
                .filter_map(|ev| ev.kv().map(|kv| (ev.event_type(), kv.key().to_vec())))
                .map(|(kind, key)| match kind {
                    EventType::Put => RawEvent::Put(key),
                    EventType::Delete => RawEvent::Delete(key),
                })
                .collect();
            // the answer that confirms the watch and the progress notifications carry no events
            if !events.is_empty() {
                return Ok(Some(events));
            }
        }
    }
}

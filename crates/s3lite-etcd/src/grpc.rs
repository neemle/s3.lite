//! The gRPC backend of the etcd client: `etcd-client` (tonic) against a real cluster.
use crate::client::{KvBackend, RawEvent, RawWatch};
use anyhow::{anyhow, Result};
use etcd_client::{Certificate, Client, ConnectOptions, DeleteOptions, EventType, GetOptions, Identity, LockOptions, PutOptions, TlsOptions, WatchOptions, WatchStream};
use std::time::Duration;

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
    pub keep_alive_time: Duration,
    pub keep_alive_timeout: Duration,
    pub username: String,
    pub password: String,
    pub tls: Option<EtcdTls>,
}

fn connect_options(cfg: &EtcdConfig) -> Result<ConnectOptions> {
    let mut opts = ConnectOptions::new();
    if !cfg.dial_timeout.is_zero() {
        opts = opts.with_connect_timeout(cfg.dial_timeout);
    }
    if !cfg.keep_alive_time.is_zero() && !cfg.keep_alive_timeout.is_zero() {
        opts = opts.with_keep_alive(cfg.keep_alive_time, cfg.keep_alive_timeout);
    }
    if !cfg.username.is_empty() {
        opts = opts.with_user(cfg.username.clone(), cfg.password.clone());
    }
    if let Some(tls) = &cfg.tls {
        opts = opts.with_tls(tls_options(tls)?);
    }
    Ok(opts)
}

fn tls_options(tls: &EtcdTls) -> Result<TlsOptions> {
    let mut o = TlsOptions::new();
    if !tls.ca_pem.is_empty() {
        o = o.ca_certificate(Certificate::from_pem(&tls.ca_pem));
    }
    if !tls.client_cert_file.is_empty() && !tls.client_key_file.is_empty() {
        let cert = std::fs::read(&tls.client_cert_file).map_err(|e| anyhow!("{}: {}", tls.client_cert_file, e))?;
        let key = std::fs::read(&tls.client_key_file).map_err(|e| anyhow!("{}: {}", tls.client_key_file, e))?;
        o = o.identity(Identity::from_pem(cert, key));
    }
    Ok(o)
}

/// The cluster behind gRPC channels (one per client, the sub-clients share it).
pub(crate) struct GrpcBackend {
    client: Client,
    endpoints: Vec<String>,
}

impl GrpcBackend {
    /// Connects to the cluster. The channel connects lazily, so a member is asked for its status: a cluster nobody answers
    /// for is an error here, like clientv3.New with its dial timeout.
    pub async fn connect(cfg: &EtcdConfig) -> Result<GrpcBackend> {
        let dial = if cfg.dial_timeout.is_zero() { Duration::from_secs(30) } else { cfg.dial_timeout };
        let connect = Client::connect(&cfg.endpoints, Some(connect_options(cfg)?));
        let client = match tokio::time::timeout(dial, connect).await {
            Ok(r) => r?,
            Err(_) => return Err(anyhow::Error::new(s3lite_ctx::CtxError::DeadlineExceeded)),
        };
        match tokio::time::timeout(dial, client.maintenance_client().status()).await {
            Ok(r) => r.map(|_| ())?,
            Err(_) => return Err(anyhow::Error::new(s3lite_ctx::CtxError::DeadlineExceeded)),
        }
        Ok(GrpcBackend { client, endpoints: cfg.endpoints.clone() })
    }
}

#[async_trait::async_trait]
impl KvBackend for GrpcBackend {
    fn endpoints(&self) -> Vec<String> {
        self.endpoints.clone()
    }

    async fn range(&self, key: Vec<u8>, prefix: bool, keys_only: bool) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        let mut opts = GetOptions::new();
        if prefix {
            opts = opts.with_prefix();
        }
        if keys_only {
            opts = opts.with_keys_only();
        }
        let resp = self.client.kv_client().get(key, Some(opts)).await?;
        Ok(resp.kvs().iter().map(|kv| (kv.key().to_vec(), kv.value().to_vec())).collect())
    }

    async fn put(&self, key: Vec<u8>, value: Vec<u8>, lease: i64) -> Result<()> {
        let opts = (lease != 0).then(|| PutOptions::new().with_lease(lease));
        self.client.kv_client().put(key, value, opts).await?;
        Ok(())
    }

    async fn delete(&self, key: Vec<u8>, prefix: bool) -> Result<()> {
        let opts = prefix.then(|| DeleteOptions::new().with_prefix());
        self.client.kv_client().delete(key, opts).await?;
        Ok(())
    }

    async fn grant(&self, ttl: i64) -> Result<i64> {
        let resp = self.client.lease_client().grant(ttl, None).await?;
        if !resp.error().is_empty() {
            return Err(anyhow!("{}", resp.error()));
        }
        Ok(resp.id())
    }

    async fn revoke(&self, lease: i64) -> Result<()> {
        self.client.lease_client().revoke(lease).await?;
        Ok(())
    }

    async fn keep_alive(&self, lease: i64) -> Result<()> {
        let (mut keeper, mut responses) = self.client.lease_client().keep_alive(lease).await?;
        keeper.keep_alive().await?;
        match responses.message().await? {
            Some(r) if r.ttl() > 0 => Ok(()),
            _ => Err(anyhow!("lease {lease} is gone")),
        }
    }

    async fn watch(&self, prefix: Vec<u8>) -> Result<Box<dyn RawWatch>> {
        let opts = WatchOptions::new().with_prefix();
        let stream = self.client.watch_client().watch(prefix, Some(opts)).await?;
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
            let Some(resp) = self.stream.message().await? else {
                return Ok(None);
            };
            if resp.canceled() {
                return Err(anyhow!("etcd watch canceled: {}", resp.cancel_reason()));
            }
            let events: Vec<RawEvent> = resp
                .events()
                .iter()
                .filter_map(|ev| ev.kv().map(|kv| (ev.event_type(), kv.key().to_vec())))
                .map(|(t, key)| match t {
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

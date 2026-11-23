//! PORT OF go-src/cmd/etcd.go (91 lines)
#![warn(unused_must_use)]
use crate::cmd::support::{ConfigError, DEFAULT_CONTEXT_TIMEOUT, Options, etcd_log_if, etcd_log_once_if};
use base64::Engine as _;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use s3lite_ctx::Ctx;
use crate::client::EtcdClient;

pub fn etcd_err_to_err(err: Option<Error>, etcd_endpoints: &[String]) -> Result<()> {
    let Some(err) = err else { return Ok(()) };
    // TODO(port): switch err { case context.DeadlineExceeded } -- compared by message
    if err.to_string() == s3lite_ctx::CtxError::DeadlineExceeded.to_string() {
        Err(anyhow!("{} {:?}", EtcdError::Unreachable, etcd_endpoints))
    } else {
        Err(anyhow!("unexpected error {err} from etcd, please check your endpoints {etcd_endpoints:?}"))
    }
}

// runs one etcd call under the default context timeout (the deadline of the ctx counts too)
async fn with_timeout<T>(ctx: &Ctx, fut: impl std::future::Future<Output = Result<T>>) -> Result<T> {
    let timeout_ctx = ctx.with_timeout(DEFAULT_CONTEXT_TIMEOUT);
    let _cancel = scopeguard::guard((), |_| timeout_ctx.cancel());
    tokio::select! {
        result = fut => result,
        _ = timeout_ctx.cancelled() => Err(anyhow::Error::new(timeout_ctx.err().unwrap_or(s3lite_ctx::CtxError::DeadlineExceeded))),
    }
}

pub async fn save_key_etcd_with_ttl(ctx: &Ctx, client: &EtcdClient, key: &str, data: &[u8], ttl: i64) -> Result<()> {
    let res = with_timeout(ctx, async {
        let lease = client.grant(ttl).await?;
        client.put(key, data, Some(lease)).await
    })
    .await;
    etcd_log_if(ctx, res.as_ref().err(), &[]);
    etcd_err_to_err(res.err(), &client.endpoints())
}

pub async fn save_key_etcd(ctx: &Ctx, client: &EtcdClient, key: &str, data: &[u8], opts: &[Options]) -> Result<()> {
    if !opts.is_empty() {
        return save_key_etcd_with_ttl(ctx, client, key, data, opts[0].ttl).await;
    }
    let res = with_timeout(ctx, client.put(key, data, None)).await;
    etcd_log_if(ctx, res.as_ref().err(), &[]);
    etcd_err_to_err(res.err(), &client.endpoints())
}

pub async fn delete_key_etcd(ctx: &Ctx, client: &EtcdClient, key: &str) -> Result<()> {
    let res = with_timeout(ctx, client.delete(key)).await;
    etcd_log_if(ctx, res.as_ref().err(), &[]);
    etcd_err_to_err(res.err(), &client.endpoints())
}

pub async fn read_key_etcd(ctx: &Ctx, client: &EtcdClient, key: &str) -> Result<Vec<u8>> {
    match with_timeout(ctx, client.get(key)).await {
        Ok(Some(value)) => Ok(value),
        Ok(None) => Err(ConfigError::NotFound.into()),
        Err(error) => {
            etcd_log_once_if(ctx, Some(&error), "etcd-retrieve-keys", &[]);
            Err(etcd_err_to_err(Some(error), &client.endpoints()).unwrap_err())
        }
    }
}

// Failures of the etcd connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum EtcdError {
    #[error("etcd is unreachable, please check your endpoints")]
    Unreachable,
}

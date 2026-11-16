//! PORT OF go-src/cmd/etcd.go (91 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::client::EtcdClient;
use once_cell::sync::Lazy;

pub fn etcdErrToErr(err: Option<Error>, etcdEndpoints: &[String]) -> Result<()> {
    let err = match err {
        None => return Ok(()),
        Some(e) => e,
    };
    // TODO(port): switch err { case context.DeadlineExceeded } -- compared by message
    if err.to_string() == s3lite_ctx::CtxError::DeadlineExceeded.to_string() {
        Err(anyhow!("{} {:?}", EtcdError::Unreachable, etcdEndpoints))
    } else {
        Err(anyhow!("unexpected error {} from etcd, please check your endpoints {:?}", err, etcdEndpoints))
    }
}

// runs one etcd call under the default context timeout (the deadline of the ctx counts too)
async fn withTimeout<T>(ctx: &Ctx, fut: impl std::future::Future<Output = Result<T>>) -> Result<T> {
    let timeoutCtx = ctx.with_timeout(defaultContextTimeout);
    let _cancel = scopeguard::guard((), |_| timeoutCtx.cancel());
    tokio::select! {
        r = fut => r,
        _ = timeoutCtx.cancelled() => Err(anyhow::Error::new(timeoutCtx.err().unwrap_or(s3lite_ctx::CtxError::DeadlineExceeded))),
    }
}

pub async fn saveKeyEtcdWithTTL(ctx: &Ctx, client: &EtcdClient, key: &str, data: &[u8], ttl: i64) -> Result<()> {
    let res = withTimeout(ctx, async {
        let lease = client.grant(ttl).await?;
        client.put(key, data, Some(lease)).await
    })
    .await;
    etcdLogIf(ctx, res.as_ref().err(), &[]);
    etcdErrToErr(res.err(), &client.endpoints())
}

pub async fn saveKeyEtcd(ctx: &Ctx, client: &EtcdClient, key: &str, data: &[u8], opts: &[options]) -> Result<()> {
    if opts.len() > 0 {
        return saveKeyEtcdWithTTL(ctx, client, key, data, opts[0].ttl).await;
    }
    let res = withTimeout(ctx, client.put(key, data, None)).await;
    etcdLogIf(ctx, res.as_ref().err(), &[]);
    etcdErrToErr(res.err(), &client.endpoints())
}

pub async fn deleteKeyEtcd(ctx: &Ctx, client: &EtcdClient, key: &str) -> Result<()> {
    let res = withTimeout(ctx, client.delete(key)).await;
    etcdLogIf(ctx, res.as_ref().err(), &[]);
    etcdErrToErr(res.err(), &client.endpoints())
}

pub async fn readKeyEtcd(ctx: &Ctx, client: &EtcdClient, key: &str) -> Result<Vec<u8>> {
    match withTimeout(ctx, client.get(key)).await {
        Ok(Some(value)) => Ok(value),
        Ok(None) => Err(ConfigError::NotFound.into()),
        Err(err) => {
            etcdLogOnceIf(ctx, Some(&err), "etcd-retrieve-keys", &[]);
            Err(etcdErrToErr(Some(err), &client.endpoints()).unwrap_err())
        }
    }
}

// Failures of the etcd connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum EtcdError {
    #[error("etcd is unreachable, please check your endpoints")]
    Unreachable,
}

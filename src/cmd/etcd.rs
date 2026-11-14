//! PORT OF go-src/cmd/etcd.go (91 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::context::{self, Context};
use crate::vendor::errors;
use crate::vendor::etcd; // go.etcd.io/etcd/client/v3
use once_cell::sync::Lazy;

pub static errEtcdUnreachable: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("etcd is unreachable, please check your endpoints");

pub fn etcdErrToErr(err: Option<Error>, etcdEndpoints: &[String]) -> Result<()> {
    let err = match err {
        None => return Ok(()),
        Some(e) => e,
    };
    // TODO(port): switch err { case context.DeadlineExceeded } -- compared by message
    if err.to_string() == context::DeadlineExceeded.to_string() {
        Err(anyhow!("{} {:?}", *errEtcdUnreachable, etcdEndpoints))
    } else {
        Err(anyhow!("unexpected error {} from etcd, please check your endpoints {:?}", err, etcdEndpoints))
    }
}

pub async fn saveKeyEtcdWithTTL(ctx: &Context, client: &etcd::Client, key: &str, data: &[u8], ttl: i64) -> Result<()> {
    let (timeoutCtx, cancel) = context::WithTimeout(ctx, defaultContextTimeout);
    let _cancel = scopeguard::guard((), |_| cancel());
    let lease = match client.Grant(&timeoutCtx, ttl).await {
        Ok(l) => l,
        Err(err) => return etcdErrToErr(Some(err), &client.Endpoints()),
    };
    let res = client.Put(&timeoutCtx, key, &String::from_utf8_lossy(data), etcd::WithLease(lease.ID)).await;
    let err = res.err();
    etcdLogIf(ctx, err.as_ref(), &[]);
    etcdErrToErr(err, &client.Endpoints())
}

pub async fn saveKeyEtcd(ctx: &Context, client: &etcd::Client, key: &str, data: &[u8], opts: &[options]) -> Result<()> {
    let (timeoutCtx, cancel) = context::WithTimeout(ctx, defaultContextTimeout);
    let _cancel = scopeguard::guard((), |_| cancel());
    if opts.len() > 0 {
        return saveKeyEtcdWithTTL(ctx, client, key, data, opts[0].ttl).await;
    }
    let res = client.Put(&timeoutCtx, key, &String::from_utf8_lossy(data), ()).await;
    let err = res.err();
    etcdLogIf(ctx, err.as_ref(), &[]);
    etcdErrToErr(err, &client.Endpoints())
}

pub async fn deleteKeyEtcd(ctx: &Context, client: &etcd::Client, key: &str) -> Result<()> {
    let (timeoutCtx, cancel) = context::WithTimeout(ctx, defaultContextTimeout);
    let _cancel = scopeguard::guard((), |_| cancel());

    let res = client.Delete(&timeoutCtx, key, ()).await;
    let err = res.err();
    etcdLogIf(ctx, err.as_ref(), &[]);
    etcdErrToErr(err, &client.Endpoints())
}

pub async fn readKeyEtcd(ctx: &Context, client: &etcd::Client, key: &str) -> Result<Vec<u8>> {
    let (timeoutCtx, cancel) = context::WithTimeout(ctx, defaultContextTimeout);
    let _cancel = scopeguard::guard((), |_| cancel());
    let resp = match client.Get(&timeoutCtx, key, ()).await {
        Ok(r) => r,
        Err(err) => {
            etcdLogOnceIf(ctx, Some(&err), "etcd-retrieve-keys", &[]);
            return Err(etcdErrToErr(Some(err), &client.Endpoints()).unwrap_err());
        }
    };
    if resp.Count == 0 {
        return Err(errConfigNotFound.clone().into());
    }
    for ev in &resp.Kvs {
        if String::from_utf8_lossy(&ev.Key) == key {
            return Ok(ev.Value.clone());
        }
    }
    Err(errConfigNotFound.clone().into())
}

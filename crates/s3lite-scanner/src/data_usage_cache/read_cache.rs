use crate::cmd::{BucketNotFound, DataUsageCache, ObjectIO, ObjectNotFound, ObjectRef};
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use std::sync::Arc;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_types::cmd::{
    InsufficientReadQuorum, StorageError,
};
use std::time::Duration;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_ports::ports::object::ReadRequest;
use anyhow::{Result, anyhow};
use tokio_util::sync::CancellationToken;
use crate::data_usage_cache::cache_read::CacheRead;

/// Reads and decodes one data usage cache object into `cache`.
async fn read_cache_object(cache: &mut DataUsageCache, ctx: &CancellationToken, store: &Arc<dyn ObjectIO>, bucket: &str, object: &str) -> Result<CacheRead> {
    let reader = store.get_object_n_info(ctx, ObjectRef::new(bucket, object), ReadRequest { rs: None, headers: ::http::HeaderMap::new() }, ObjectOptions { no_lock: true, ..Default::default() }).await;
    let mut reader = match reader {
        Ok(reader) => reader,
        Err(error) if s3lite_errkit::find::<_, ObjectNotFound>(&error).is_some() || s3lite_errkit::find::<_, BucketNotFound>(&error).is_some() => return Ok(CacheRead::Missing),
        Err(error) if s3lite_errkit::find::<_, InsufficientReadQuorum>(&error).is_some() || s3lite_errkit::find::<_, StorageError>(&error).is_some() => return Ok(CacheRead::Unavailable),
        Err(error) => return Err(error),
    };
    let data = s3lite_rt::io::read_all(&mut reader.reader).await;
    let failed = match data {
        Ok(data) => cache.deserialize(&mut &data[..]).is_err(),
        Err(_) => true,
    };
    let _ = reader.close(); // Go ignores the returned error
    Ok(CacheRead::Read { failed })
}

/// load := func(name string, timeout time.Duration) (bool, error)
pub(super) async fn load_attempt(cache: &mut DataUsageCache, ctx: &CancellationToken, store: &Arc<dyn ObjectIO>, name: &str, timeout: Duration) -> Result<bool> {
    // Abandon if more than time.Minute, so we don't hold up scanner.
    // drive timeout by default is 2 minutes, we do not need to wait longer.
    let ctx = ctx.child_token();
    let ctx2 = ctx.clone();
    let _cancel = scopeguard::guard((), move |_| ctx2.cancel());
    // TODO(port): context.WithTimeout -> wrap the whole body in tokio::time::timeout
    let body = async {
        let meta_path = path_join(&[BUCKET_META_PREFIX, name]);
        let read = match read_cache_object(cache, &ctx, store, store.store_sys_dirs().meta(), &meta_path).await? {
            CacheRead::Missing => read_cache_object(cache, &ctx, store, store.store_sys_dirs().buckets(), name).await?,
            read => read,
        };
        Ok(read.should_retry())
    };
    tokio::time::timeout(timeout, body)
        .await
        .unwrap_or_else(|_| Err(anyhow!("context deadline exceeded")))
}

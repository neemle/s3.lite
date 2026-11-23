use crate::cmd::{Ctx, DataUsageCache};
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use std::sync::Arc;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_types::cmd::to_object_err;
use std::time::Duration;
use crate::cmd::{ObjectIO, save_config, scanner_log_once_if};
use anyhow::{Result, anyhow};
use async_trait::async_trait;
use rand::RngExt;
use tokio_util::sync::CancellationToken;
use crate::data_usage_cache::read_cache::load_attempt;

/// Loading and saving a cache through an `objectIO`.
#[async_trait]
pub trait DataUsageCacheIO {
    async fn load(&mut self, ctx: &CancellationToken, store: Arc<dyn ObjectIO>, name: &str) -> Result<()>;
    async fn save(&self, saves: &tokio::sync::Semaphore, ctx: &CancellationToken, store: Arc<dyn ObjectIO>, name: &str) -> Result<()>;
}

#[async_trait]
impl DataUsageCacheIO for DataUsageCache {
    // load the cache content with name from sysMetaBackgroundOpsBucket.
    // Only backend errors are returned as errors.
    // The loader is optimistic and has no locking, but tries 5 times before giving up.
    // If the object is not found, a nil error with empty data usage cache is returned.
    async fn load(&mut self, ctx: &CancellationToken, store: Arc<dyn ObjectIO>, name: &str) -> Result<()> {
        // By default, empty data usage cache
        *self = DataUsageCache::default();

        // Caches are read+written without locks,
        let mut retries = 0;
        while retries < 5 {
            let retry = match load_attempt(self, ctx, &store, name, Duration::from_secs(60)).await {
                Ok(value) => value,
                Err(error) => {
                    return Err(to_object_err(error, &[store.store_sys_dirs().buckets(), name]));
                }
            };
            if !retry {
                break;
            }
            let r2 = load_attempt(self, ctx, &store, &format!("{name}.bkp"), Duration::from_secs(30)).await;
            if let Ok(retry) = r2
                && !retry {
                    // Only return when we have valid data from the backup
                    break;
                }
            retries += 1;
            let ns = rand::rng().random_range(0..1_000_000_000u64);
            tokio::time::sleep(Duration::from_nanos(ns)).await;
        }

        if retries == 5 {
            scanner_log_once_if(&Ctx::from(ctx), anyhow!("maximum retry reached to load the data usage cache `{name}`"), "retry-loading-data-usage-cache", &[]);
        }

        Ok(())
    }

    // save the content of the cache to sysMetaBackgroundOpsBucket with the provided name.
    // Note that no locking is done when saving.
    async fn save(&self, saves: &tokio::sync::Semaphore, ctx: &CancellationToken, store: Arc<dyn ObjectIO>, name: &str) -> Result<()> {
        let _permit = tokio::select! {
            _ = ctx.cancelled() => {
                return Err(anyhow!("context canceled"));
            }
            permit = saves.acquire() => permit.unwrap(),
        };

        // bytebufferpool.Get() -> Vec<u8>
        let mut buffer: Vec<u8> = Vec::new();

        self.serialize_to(&mut buffer)?;

        // save := func(name string, timeout time.Duration) error
        let save = |name: String, timeout: Duration| {
            let store = store.clone();
            let ctx = ctx.clone();
            let buffer = buffer.clone();
            async move {
                // Abandon if more than a minute, so we don't hold up scanner.
                tokio::time::timeout(
                    timeout,
                    save_config(&Ctx::from(&ctx), &*store, &path_join(&[BUCKET_META_PREFIX, &name]), &buffer),
                )
                .await
                .unwrap_or_else(|_| Err(anyhow!("context deadline exceeded")))
            }
        };

        // drive timeout by default is 2 minutes, we do not need to wait longer.
        let res = save(name.to_string(), Duration::from_secs(60)).await;
        // defer save(name+".bkp", 5*time.Second) // Keep a backup as well
        let _ = save(format!("{name}.bkp"), Duration::from_secs(5)).await;
        res
    }
}

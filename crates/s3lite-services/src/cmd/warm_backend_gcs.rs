//! PORT OF go-src/cmd/warm-backend-gcs.go (229 lines), on the `object_store` crate (see `warm_backend_objstore`).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::admin_types;
use async_trait::async_trait;
use object_store::gcp::GoogleCloudStorageBuilder;
use std::collections::HashMap;
use std::sync::Arc;

pub struct WarmBackendGCS {
    pub tier: CloudTier,
}


#[async_trait]
impl WarmBackend for WarmBackendGCS {
    async fn put_with_meta(&self, key: &str, data: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64, metadata: HashMap<String, String>) -> Result<RemoteVersionID> {
        // FIXME: add support for remote version ID in GCS remote tier and remove this.
        // Currently it's a no-op.
        self.tier.put(key, data, length, metadata).await?;
        Ok(RemoteVersionID(String::new()))
    }

    async fn put(&self, key: &str, data: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64) -> Result<RemoteVersionID> {
        self.put_with_meta(key, data, length, HashMap::new()).await
    }

    async fn get_value(&self, key: &str, _rv: RemoteVersionID, options: WarmBackendGetOpts) -> Result<Box<dyn tokio::io::AsyncRead + Unpin + Send>> {
        self.tier.get(key, options.start_offset, options.length).await
    }

    async fn remove_entries(&self, key: &str, _rv: RemoteVersionID) -> Result<()> {
        self.tier.remove(key).await
    }

    async fn in_use(&self) -> Result<bool> {
        self.tier.in_use().await
    }
}

pub(crate) async fn new_warm_backend_gcs(conf: admin_types::TierGCS, tier: &str) -> Result<WarmBackendGCS> {
    // Validation code
    if conf.creds.is_empty() {
        return Err(anyhow::anyhow!("empty credentials unsupported"));
    }

    if conf.bucket.is_empty() {
        return Err(anyhow::anyhow!("no bucket name was provided"));
    }

    let creds_json = String::from_utf8(conf.get_credential_json()?)?;
    let agent = format!("gcs-tier-{tier}/{RELEASE_TAG}");
    let options = tier_client_options().with_user_agent(object_store::HeaderValue::from_str(&agent)?);
    let store = GoogleCloudStorageBuilder::new()
        .with_bucket_name(conf.bucket.clone())
        .with_service_account_key(creds_json)
        .with_retry(tier_retry_config())
        .with_client_options(options)
        .build()?;
    Ok(WarmBackendGCS {
        tier: CloudTier {
            store: Arc::new(store),
            bucket: conf.bucket.clone(),
            prefix: conf.prefix.clone(),
            storage_class: conf.storage_class,
        },
    })
}

#[cfg(test)]
mod tests;

//! PORT OF go-src/cmd/warm-backend-gcs.go (229 lines), on the `object_store` crate (see `warm_backend_objstore`).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::madmin;
use async_trait::async_trait;
use object_store::gcp::GoogleCloudStorageBuilder;
use std::collections::HashMap;
use std::sync::Arc;

pub struct warmBackendGCS {
    pub tier: CloudTier,
}

impl warmBackendGCS {
    pub fn getDest(&self, object: &str) -> String {
        self.tier.getDest(object)
    }

    fn storageClass(&self) -> Option<&str> {
        (!self.tier.StorageClass.is_empty()).then_some(self.tier.StorageClass.as_str())
    }
}

#[async_trait]
impl WarmBackend for warmBackendGCS {
    async fn PutWithMeta(&self, key: &str, data: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64, meta: HashMap<String, String>) -> Result<remoteVersionID> {
        // FIXME: add support for remote version ID in GCS remote tier and remove this.
        // Currently it's a no-op.
        self.tier.put(key, data, length, meta, self.storageClass()).await?;
        Ok(remoteVersionID(String::new()))
    }

    async fn Put(&self, key: &str, data: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64) -> Result<remoteVersionID> {
        self.PutWithMeta(key, data, length, HashMap::new()).await
    }

    async fn Get(&self, key: &str, rv: remoteVersionID, opts: WarmBackendGetOpts) -> Result<Box<dyn tokio::io::AsyncRead + Unpin + Send>> {
        self.tier.get(key, opts.startOffset, opts.length).await
    }

    async fn Remove(&self, key: &str, rv: remoteVersionID) -> Result<()> {
        self.tier.remove(key).await
    }

    async fn InUse(&self) -> Result<bool> {
        self.tier.inUse().await
    }
}

pub async fn newWarmBackendGCS(conf: madmin::TierGCS, tier: &str) -> Result<warmBackendGCS> {
    // Validation code
    if conf.Creds == "" {
        return Err(anyhow::anyhow!("empty credentials unsupported"));
    }

    if conf.Bucket == "" {
        return Err(anyhow::anyhow!("no bucket name was provided"));
    }

    let credsJSON = String::from_utf8(conf.GetCredentialJSON()?)?;
    let agent = format!("gcs-tier-{}/{}", tier, ReleaseTag);
    let options = tierClientOptions().with_user_agent(object_store::HeaderValue::from_str(&agent)?);
    let store = GoogleCloudStorageBuilder::new()
        .with_bucket_name(conf.Bucket.clone())
        .with_service_account_key(credsJSON)
        .with_retry(tierRetryConfig())
        .with_client_options(options)
        .build()?;
    Ok(warmBackendGCS {
        tier: CloudTier {
            store: Arc::new(store),
            Bucket: conf.Bucket.clone(),
            Prefix: conf.Prefix.clone(),
            StorageClass: conf.StorageClass.clone(),
        },
    })
}

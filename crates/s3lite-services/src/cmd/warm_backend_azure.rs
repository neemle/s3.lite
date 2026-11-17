//! PORT OF go-src/cmd/warm-backend-azure.go (249 lines), on the `object_store` crate (see `warm_backend_objstore`).
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::admin_types;
use async_trait::async_trait;
use object_store::azure::MicrosoftAzureBuilder;
use std::collections::HashMap;
use std::sync::Arc;

/// The access tiers a blob can be uploaded with (`blob.PossibleAccessTierValues`).
const AZURE_ACCESS_TIERS: [&str; 16] =
    ["Archive", "Cold", "Cool", "Hot", "P10", "P15", "P20", "P30", "P4", "P40", "P50", "P6", "P60", "P70", "P80", "Premium"];

pub struct warmBackendAzure {
    pub tier: CloudTier,
}

// the configured storage class as an Azure access tier (empty when unset or not a known tier)
fn accessTier(storageClass: &str) -> String {
    AZURE_ACCESS_TIERS.iter().find(|t| t.eq_ignore_ascii_case(storageClass)).map_or_default(std::string::ToString::to_string)
}

impl warmBackendAzure {
    pub fn getDest(&self, object: &str) -> String {
        self.tier.getDest(object)
    }
}

#[async_trait]
impl WarmBackend for warmBackendAzure {
    async fn PutWithMeta(&self, object: &str, r: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64, meta: HashMap<String, String>) -> Result<remoteVersionID> {
        let vid = self.tier.put(object, r, length, meta).await?;
        Ok(remoteVersionID(vid))
    }

    async fn Put(&self, object: &str, r: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64) -> Result<remoteVersionID> {
        self.PutWithMeta(object, r, length, HashMap::new()).await
    }

    async fn Get(&self, object: &str, rv: remoteVersionID, opts: WarmBackendGetOpts) -> Result<Box<dyn tokio::io::AsyncRead + Unpin + Send>> {
        if opts.startOffset < 0 {
            return Err(anyhow::Error::new(InvalidRange::default()));
        }
        self.tier.get(object, opts.startOffset, opts.length).await
    }

    async fn Remove(&self, object: &str, rv: remoteVersionID) -> Result<()> {
        self.tier.remove(object).await
    }

    async fn InUse(&self) -> Result<bool> {
        self.tier.inUse().await
    }
}

#[derive(Clone, Default)]
pub struct azureConf {
    pub TierAzure: admin_types::TierAzure,
}

impl azureConf {
    pub fn Validate(&self) -> Result<()> {
        let conf = &self.TierAzure;
        if conf.AccountName.is_empty() {
            return Err(anyhow::anyhow!("the account name is required"));
        } else if !conf.AccountKey.is_empty() && (!conf.SPAuth.TenantID.is_empty() || !conf.SPAuth.ClientID.is_empty() || !conf.SPAuth.ClientSecret.is_empty()) {
            return Err(anyhow::anyhow!("multiple authentication mechanisms are provided"));
        } else if conf.AccountKey.is_empty() && (conf.SPAuth.TenantID.is_empty() || conf.SPAuth.ClientID.is_empty() || conf.SPAuth.ClientSecret.is_empty()) {
            return Err(anyhow::anyhow!("no authentication mechanism was provided"));
        }

        if conf.Bucket.is_empty() {
            return Err(anyhow::anyhow!("no bucket name was provided"));
        }

        Ok(())
    }

    /// The blob store of the configuration: shared key or service principal credentials, the default or the given
    /// endpoint (plain HTTP endpoints, as of the emulators and test servers, are allowed).
    pub fn NewStore(&self) -> Result<Arc<dyn object_store::ObjectStore>> {
        let conf = &self.TierAzure;
        self.Validate()?;

        let mut b = MicrosoftAzureBuilder::new()
            .with_account(conf.AccountName.clone())
            .with_container_name(conf.Bucket.clone())
            .with_retry(tierRetryConfig())
            .with_client_options(tierClientOptions());
        if !conf.Endpoint.is_empty() {
            b = b.with_endpoint(conf.Endpoint.clone()).with_allow_http(conf.Endpoint.starts_with("http://"));
        }
        b = if conf.IsSPEnabled() {
            b.with_client_secret_authorization(conf.SPAuth.ClientID.clone(), conf.SPAuth.ClientSecret.clone(), conf.SPAuth.TenantID.clone())
        } else {
            b.with_access_key(conf.AccountKey.clone())
        };
        Ok(Arc::new(b.build()?))
    }
}

pub fn newWarmBackendAzure(conf: admin_types::TierAzure, _: &str) -> Result<warmBackendAzure> {
    let store = azureConf { TierAzure: conf.clone() }.NewStore()?;

    Ok(warmBackendAzure {
        tier: CloudTier {
            store,
            Bucket: conf.Bucket.clone(),
            Prefix: conf.Prefix.trim_end_matches(slashSeparator).to_string(),
            StorageClass: accessTier(&conf.StorageClass),
        },
    })
}

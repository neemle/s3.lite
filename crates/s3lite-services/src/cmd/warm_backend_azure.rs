//! PORT OF go-src/cmd/warm-backend-azure.go (249 lines), on the `object_store` crate (see `warm_backend_objstore`).
#![warn(unused_must_use)]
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

pub struct WarmBackendAzure {
    pub tier: CloudTier,
}

// the configured storage class as an Azure access tier (empty when unset or not a known tier)
fn access_tier(storage_class: &str) -> String {
    AZURE_ACCESS_TIERS.iter().find(|tier| tier.eq_ignore_ascii_case(storage_class)).map_or_default(std::string::ToString::to_string)
}


#[async_trait]
impl WarmBackend for WarmBackendAzure {
    async fn put_with_meta(&self, object: &str, reader: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64, metadata: HashMap<String, String>) -> Result<RemoteVersionID> {
        let version_id = self.tier.put(object, reader, length, metadata).await?;
        Ok(RemoteVersionID(version_id))
    }

    async fn put(&self, object: &str, reader: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64) -> Result<RemoteVersionID> {
        self.put_with_meta(object, reader, length, HashMap::new()).await
    }

    async fn get_value(&self, object: &str, _rv: RemoteVersionID, options: WarmBackendGetOpts) -> Result<Box<dyn tokio::io::AsyncRead + Unpin + Send>> {
        if options.start_offset < 0 {
            return Err(anyhow::Error::new(InvalidRange::default()));
        }
        self.tier.get(object, options.start_offset, options.length).await
    }

    async fn remove_entries(&self, object: &str, _rv: RemoteVersionID) -> Result<()> {
        self.tier.remove(object).await
    }

    async fn in_use(&self) -> Result<bool> {
        self.tier.in_use().await
    }
}

#[derive(Clone, Default)]
pub(crate) struct AzureConf {
    pub tier_azure: admin_types::TierAzure,
}

impl AzureConf {
    pub fn ensure_valid(&self) -> Result<()> {
        let conf = &self.tier_azure;
        if conf.account_name.is_empty() {
            return Err(anyhow::anyhow!("the account name is required"));
        } else if !conf.account_key.is_empty() && (!conf.sp_auth.tenant_id.is_empty() || !conf.sp_auth.client_id.is_empty() || !conf.sp_auth.client_secret.is_empty()) {
            return Err(anyhow::anyhow!("multiple authentication mechanisms are provided"));
        } else if conf.account_key.is_empty() && (conf.sp_auth.tenant_id.is_empty() || conf.sp_auth.client_id.is_empty() || conf.sp_auth.client_secret.is_empty()) {
            return Err(anyhow::anyhow!("no authentication mechanism was provided"));
        }

        if conf.bucket.is_empty() {
            return Err(anyhow::anyhow!("no bucket name was provided"));
        }

        Ok(())
    }

    /// The blob store of the configuration: shared key or service principal credentials, the default or the given
    /// endpoint (plain HTTP endpoints, as of the emulators and test servers, are allowed).
    pub(crate) fn new_store(&self) -> Result<Arc<dyn object_store::ObjectStore>> {
        let conf = &self.tier_azure;
        self.ensure_valid()?;

        let mut builder = MicrosoftAzureBuilder::new()
            .with_account(conf.account_name.clone())
            .with_container_name(conf.bucket.clone())
            .with_retry(tier_retry_config())
            .with_client_options(tier_client_options());
        if !conf.endpoint.is_empty() {
            builder = builder.with_endpoint(conf.endpoint.clone()).with_allow_http(conf.endpoint.starts_with("http://"));
        }
        builder = if conf.is_sp_enabled() {
            builder.with_client_secret_authorization(conf.sp_auth.client_id.clone(), conf.sp_auth.client_secret.clone(), conf.sp_auth.tenant_id.clone())
        } else {
            builder.with_access_key(conf.account_key.clone())
        };
        Ok(Arc::new(builder.build()?))
    }
}

pub(crate) fn new_warm_backend_azure(conf: admin_types::TierAzure, _: &str) -> Result<WarmBackendAzure> {
    let store = AzureConf { tier_azure: conf.clone() }.new_store()?;

    Ok(WarmBackendAzure {
        tier: CloudTier {
            store,
            bucket: conf.bucket.clone(),
            prefix: conf.prefix.trim_end_matches(SLASH_PATH_SEPARATOR).to_string(),
            storage_class: access_tier(&conf.storage_class),
        },
    })
}

#[cfg(test)]
mod tests;

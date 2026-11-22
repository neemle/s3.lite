//! Items lowered out of `cmd/warm_backend_gcs` so that the crates form a DAG (services split, phase A).

use crate::cmd::CloudTier;
use crate::cmd::Result;
use crate::cmd::tier_client_options;
use crate::cmd::tier_retry_config;
use s3lite_admin_types;
use async_trait::async_trait;
use object_store::gcp::GoogleCloudStorageBuilder;
use std::collections::HashMap;
use std::sync::Arc;

pub struct WarmBackendGCS {
    pub tier: CloudTier,
}

pub async fn new_warm_backend_gcs(conf: admin_types::TierGCS, tier: &str) -> Result<WarmBackendGCS> {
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

//! Items lowered out of `cmd/warm_backend_remote` so that the crates form a DAG (services split, phase A).

use crate::cmd::RELEASE_TAG;
use crate::cmd::Result;
use s3lite_kernel::domain::kernel::objnames::SLASH_PATH_SEPARATOR;
use crate::cmd::WarmBackendS3;
use async_trait::async_trait;
use std::collections::HashMap;
use s3lite_admin_types;
use s3lite_s3client as s3c;
use s3lite_s3client::pkg::credentials;

pub struct WarmBackendRemote {
    pub warm_backend_s3: WarmBackendS3,
}

pub fn new_warm_backend_srv(replication: &ReplState, conf: admin_types::TierSrv, tier: &str) -> Result<WarmBackendRemote> {
    // Validation of credentials
    if conf.access_key.is_empty() || conf.secret_key.is_empty() {
        return Err(anyhow::anyhow!("both access and secret keys are required"));
    }

    if conf.bucket.is_empty() {
        return Err(anyhow::anyhow!("no bucket name was provided"));
    }

    let endpoint = url::Url::parse(&conf.endpoint)?;

    let creds = credentials::new_static_v4(&conf.access_key, &conf.secret_key, "");
    let opts = s3c::Options {
        creds: creds,
        secure: endpoint.scheme() == "https",
        transport: replication.remote_target_transport.clone(),
        max_retries: s3c::NO_RETRIES,
        ..Default::default()
    };
    let host = endpoint.host_str().unwrap_or("");
    let host = endpoint.port().map_or_else(|| host.to_string(), |port| format!("{host}:{port}"));
    let client = s3c::new(&host, opts)?;
    client.set_app_info(&format!("minio-tier-{tier}"), RELEASE_TAG);

    let core = s3c::Core { client: client.clone() };
    Ok(WarmBackendRemote {
        warm_backend_s3: WarmBackendS3 {
            client,
            core,
            bucket: conf.bucket.clone(),
            prefix: conf.prefix.trim_end_matches(SLASH_PATH_SEPARATOR).to_string(),
            storage_class: String::new(),
        },
    })
}

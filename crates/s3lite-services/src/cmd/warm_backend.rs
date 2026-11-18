//! PORT OF go-src/cmd/warm-backend.go (159 lines). The WarmBackend port, its option / error vocabulary and
//! checkWarmBackend live in the crate `s3lite-ports` (W3 phase 3); `newWarmBackend` stays here because it instantiates
//! the concrete tier adapters (S3, Azure, GCS, remote server) of this crate and logs through the global context.
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::admin_types;

pub use s3lite_ports::cmd::warm_backend::*;

/// newWarmBackend instantiates the tier type specific WarmBackend, runs
/// checkWarmBackend on it.
pub async fn new_warm_backend(replication: &ReplState, tier: admin_types::TierConfig, probe: bool) -> Result<Box<dyn WarmBackend>> {
    let backend: Result<Box<dyn WarmBackend>> = if tier.type_ == admin_types::S3 {
        new_warm_backend_s3(replication, tier.s3.clone().unwrap(), &tier.name).map(|adapter| Box::new(adapter) as Box<dyn WarmBackend>)
    } else if tier.type_ == admin_types::AZURE {
        new_warm_backend_azure(tier.azure.clone().unwrap(), &tier.name).map(|adapter| Box::new(adapter) as Box<dyn WarmBackend>)
    } else if tier.type_ == admin_types::GCS {
        new_warm_backend_gcs(tier.gcs.clone().unwrap(), &tier.name).await.map(|adapter| Box::new(adapter) as Box<dyn WarmBackend>)
    } else if tier.type_ == admin_types::SRV {
        new_warm_backend_srv(replication, tier.srv.clone().unwrap(), &tier.name).map(|adapter| Box::new(adapter) as Box<dyn WarmBackend>)
    } else {
        return Err(anyhow::Error::new(ERR_TIER_TYPE_UNSUPPORTED.clone()));
    };
    let Ok(backend) = backend.inspect_err(|err| tier_log_if(&GLOBAL_CONTEXT, err, &[])) else {
        return Err(anyhow::Error::new(ERR_TIER_INVALID_CONFIG.clone()));
    };

    if probe {
        check_warm_backend(&*backend).await?;
    }

    Ok(backend)
}

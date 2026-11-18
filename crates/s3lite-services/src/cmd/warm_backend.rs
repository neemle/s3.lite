//! PORT OF go-src/cmd/warm-backend.go (159 lines). The WarmBackend port, its option / error vocabulary and
//! checkWarmBackend live in the crate `s3lite-ports` (W3 phase 3); `newWarmBackend` stays here because it instantiates
//! the concrete tier adapters (S3, Azure, GCS, remote server) of this crate and logs through the global context.
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::admin_types;

pub use s3lite_ports::cmd::warm_backend::*;

/// The backend specific part of a tier configuration (its type names which one is set).
fn section_of<Section: Clone>(section: &Option<Section>, tier: &str) -> Result<Section> {
    section.clone().ok_or_else(|| anyhow!("the backend configuration of tier {tier} is missing"))
}

/// newWarmBackend instantiates the tier type specific WarmBackend, runs
/// checkWarmBackend on it.
pub async fn new_warm_backend(replication: &ReplState, tier: admin_types::TierConfig, probe: bool) -> Result<Box<dyn WarmBackend>> {
    let name = tier.name.as_str();
    let backend: Result<Box<dyn WarmBackend>> = match tier.type_ {
        admin_types::S3 => section_of(&tier.s3, name).and_then(|conf| new_warm_backend_s3(replication, conf, name)).map(|adapter| Box::new(adapter) as Box<dyn WarmBackend>),
        admin_types::AZURE => section_of(&tier.azure, name).and_then(|conf| new_warm_backend_azure(conf, name)).map(|adapter| Box::new(adapter) as Box<dyn WarmBackend>),
        admin_types::GCS => match section_of(&tier.gcs, name) {
            Ok(conf) => new_warm_backend_gcs(conf, name).await.map(|adapter| Box::new(adapter) as Box<dyn WarmBackend>),
            Err(error) => Err(error),
        },
        admin_types::SRV => section_of(&tier.srv, name).and_then(|conf| new_warm_backend_srv(replication, conf, name)).map(|adapter| Box::new(adapter) as Box<dyn WarmBackend>),
        _ => return Err(anyhow::Error::new(ERR_TIER_TYPE_UNSUPPORTED.clone())),
    };
    let Ok(backend) = backend.inspect_err(|err| tier_log_if(&GLOBAL_CONTEXT, err, &[])) else {
        return Err(anyhow::Error::new(ERR_TIER_INVALID_CONFIG.clone()));
    };

    if probe {
        check_warm_backend(&*backend).await?;
    }

    Ok(backend)
}

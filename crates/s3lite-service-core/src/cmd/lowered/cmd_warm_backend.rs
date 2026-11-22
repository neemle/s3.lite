//! Items lowered out of `cmd/warm_backend` so that the crates form a DAG (services split, phase A).

use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::ports::tier::WarmBackend;
use crate::cmd::ReplState;
use s3lite_types::reloc::usage::ERR_TIER_INVALID_CONFIG;
use s3lite_types::reloc::usage::ERR_TIER_TYPE_UNSUPPORTED;
use anyhow::Result;
use anyhow::anyhow;
use s3lite_ports::cmd::check_warm_backend;
use crate::cmd::new_warm_backend_azure;
use crate::cmd::new_warm_backend_gcs;
use crate::cmd::new_warm_backend_s3;
use crate::cmd::new_warm_backend_srv;
use crate::cmd::tier_log_if;
use s3lite_admin_types as admin_types;

/// The backend specific part of a tier configuration (its type names which one is set).
pub(crate) fn section_of<Section: Clone>(section: &Option<Section>, tier: &str) -> Result<Section> {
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

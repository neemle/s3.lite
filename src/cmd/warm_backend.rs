//! PORT OF go-src/cmd/warm-backend.go (159 lines). The WarmBackend port, its option / error vocabulary and
//! checkWarmBackend live in the crate `s3lite-ports` (W3 phase 3); `newWarmBackend` stays here because it instantiates
//! the concrete tier adapters (S3, Azure, GCS, remote server) of this crate and logs through the global context.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::madmin;

pub use s3lite_ports::cmd::warm_backend::*;

/// newWarmBackend instantiates the tier type specific WarmBackend, runs
/// checkWarmBackend on it.
pub async fn newWarmBackend(tier: madmin::TierConfig, probe: bool) -> Result<Box<dyn WarmBackend>> {
    let d: Result<Box<dyn WarmBackend>>;
    if tier.Type == madmin::S3 {
        d = newWarmBackendS3(tier.S3.clone().unwrap(), &tier.Name).map(|b| Box::new(b) as Box<dyn WarmBackend>);
    } else if tier.Type == madmin::Azure {
        d = newWarmBackendAzure(tier.Azure.clone().unwrap(), &tier.Name).map(|b| Box::new(b) as Box<dyn WarmBackend>);
    } else if tier.Type == madmin::GCS {
        d = newWarmBackendGCS(tier.GCS.clone().unwrap(), &tier.Name).await.map(|b| Box::new(b) as Box<dyn WarmBackend>);
    } else if tier.Type == madmin::Srv {
        d = newWarmBackendSrv(tier.Srv.clone().unwrap(), &tier.Name).map(|b| Box::new(b) as Box<dyn WarmBackend>);
    } else {
        return Err(anyhow::Error::new(errTierTypeUnsupported.clone()));
    }
    let d = match d {
        Ok(d) => d,
        Err(err) => {
            tierLogIf(&GlobalContext, &err, &[]);
            return Err(anyhow::Error::new(errTierInvalidConfig.clone()));
        }
    };

    if probe {
        checkWarmBackend(&*d).await?;
    }

    Ok(d)
}

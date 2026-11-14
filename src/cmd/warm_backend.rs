//! PORT OF go-src/cmd/warm-backend.go (159 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use async_trait::async_trait;
use std::collections::HashMap;
use crate::madmin;
use crate::internal::http as xhttp;

/// WarmBackendGetOpts is used to express byte ranges within an object. The zero
/// value represents the entire byte range of an object.
#[derive(Clone, Default)]
pub struct WarmBackendGetOpts {
    pub startOffset: i64,
    pub length: i64,
}

pub use crate::ports::tier::WarmBackend;

pub const probeObject: &str = "probeobject";

/// checkWarmBackend checks if tier config credentials have sufficient privileges
/// to perform all operations defined in the WarmBackend interface.
pub async fn checkWarmBackend(w: &dyn WarmBackend) -> Result<()> {
    let remoteVersionIDv = match w.Put(probeObject, Box::new(std::io::Cursor::new(b"Silo!".to_vec())), 5).await {
        Ok(v) => v,
        Err(err) => {
            if err.downcast_ref::<BackendDown>().is_some() {
                return Err(err);
            }
            return Err(anyhow::Error::new(tierPermErr {
                Op: tierPut,
                Err: err,
            }));
        }
    };

    match w.Get(probeObject, remoteVersionID("".to_string()), WarmBackendGetOpts::default()).await {
        Ok(mut r) => {
            // xhttp.DrainBody(r): discard remaining bytes, then drop (close).
            let _ = tokio::io::copy(&mut r, &mut tokio::io::sink()).await;
        }
        Err(err) => {
            if err.downcast_ref::<BackendDown>().is_some() {
                return Err(err);
            }
            if isErrBucketNotFound(&err) {
                return Err(anyhow::Error::new(errTierBucketNotFound.clone()));
            } else if isErrSignatureDoesNotMatch(&err) {
                return Err(anyhow::Error::new(errTierInvalidCredentials.clone()));
            } else {
                return Err(anyhow::Error::new(tierPermErr {
                    Op: tierGet,
                    Err: err,
                }));
            }
        }
    }
    if let Err(err) = w.Remove(probeObject, remoteVersionIDv).await {
        if err.downcast_ref::<BackendDown>().is_some() {
            return Err(err);
        }
        return Err(anyhow::Error::new(tierPermErr {
            Op: tierDelete,
            Err: err,
        }));
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct tierOp(pub u8);

// _ tierOp = iota
pub const tierGet: tierOp = tierOp(1);
pub const tierPut: tierOp = tierOp(2);
pub const tierDelete: tierOp = tierOp(3);

impl tierOp {
    pub fn String(&self) -> String {
        match *self {
            tierGet => return "GET".to_string(),
            tierPut => return "PUT".to_string(),
            tierDelete => return "DELETE".to_string(),
            _ => {}
        }
        "UNKNOWN".to_string()
    }
}

impl std::fmt::Display for tierOp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.String())
    }
}

#[derive(Debug)]
pub struct tierPermErr {
    pub Op: tierOp,
    pub Err: anyhow::Error,
}

impl tierPermErr {
    pub fn Error(&self) -> String {
        format!("failed to perform {}: {}", self.Op, self.Err)
    }
}

impl std::fmt::Display for tierPermErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}

impl std::error::Error for tierPermErr {}

pub fn errIsTierPermError(err: &anyhow::Error) -> bool {
    err.chain().any(|e| e.downcast_ref::<tierPermErr>().is_some())
}

/// remoteVersionID represents the version id of an object in the remote tier.
/// Its usage is remote tier cloud implementation specific.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct remoteVersionID(pub String);

impl std::fmt::Display for remoteVersionID {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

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
    } else if tier.Type == madmin::MinIO {
        d = newWarmBackendMinIO(tier.MinIO.clone().unwrap(), &tier.Name).map(|b| Box::new(b) as Box<dyn WarmBackend>);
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

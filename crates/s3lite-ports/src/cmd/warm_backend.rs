//! PORT OF go-src/cmd/warm-backend.go (159 lines): the WarmBackend port and the probe that checks a tier's privileges.
//! `newWarmBackend`, which instantiates the concrete tier adapters, stays in the root crate.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use async_trait::async_trait;
use std::collections::HashMap;
use std::sync::LazyLock;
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

// error returned when remote tier bucket is not found
pub static errTierBucketNotFound: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    Code: "XMinioAdminTierBucketNotFound".to_string(),
    Message: "Remote tier bucket not found".to_string(),
    StatusCode: 400,
});
// error returned when remote tier credentials are invalid.
pub static errTierInvalidCredentials: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    Code: "XMinioAdminTierInvalidCredentials".to_string(),
    Message: "Invalid remote tier credentials".to_string(),
    StatusCode: 400,
});

pub const probeObject: &str = "probeobject";

/// checkWarmBackend checks if tier config credentials have sufficient privileges
/// to perform all operations defined in the WarmBackend interface.
///
/// The probe object is removed again whenever the put succeeded, also when the get fails (upstream leaves it behind
/// on the tier in that case). The removal after a failed get is best effort: the error of the get is the one reported.
pub async fn checkWarmBackend(w: &dyn WarmBackend) -> Result<()> {
    let remoteVersionIDv = match w.Put(probeObject, Box::new(std::io::Cursor::new(b"s3.lite!".to_vec())), 5).await {
        Ok(v) => v,
        Err(err) => return Err(probeError(err, tierPut)),
    };
    match w.Get(probeObject, remoteVersionID("".to_string()), WarmBackendGetOpts::default()).await {
        Ok(mut r) => {
            // xhttp.DrainBody(r): discard remaining bytes, then drop (close).
            let _ = tokio::io::copy(&mut r, &mut tokio::io::sink()).await;
        }
        Err(err) => {
            if s3lite_errkit::find::<_, BackendDown>(&err).is_none() {
                // The put went through: do not leave the probe object on the tier.
                let _ = w.Remove(probeObject, remoteVersionIDv).await;
            }
            return Err(probeGetError(err));
        }
    }
    match w.Remove(probeObject, remoteVersionIDv).await {
        Ok(()) => Ok(()),
        Err(err) => Err(probeError(err, tierDelete)),
    }
}

// probeError maps a failed probe operation: a down backend is reported as is, anything else as missing privileges.
fn probeError(err: anyhow::Error, op: tierOp) -> anyhow::Error {
    if s3lite_errkit::find::<_, BackendDown>(&err).is_some() {
        return err;
    }
    anyhow::Error::new(tierPermErr { Op: op, Err: err })
}

// probeGetError is probeError for the get, which also tells a missing bucket and bad credentials apart.
fn probeGetError(err: anyhow::Error) -> anyhow::Error {
    if s3lite_errkit::find::<_, BackendDown>(&err).is_some() {
        err
    } else if isErrBucketNotFound(&err) {
        anyhow::Error::new(errTierBucketNotFound.clone())
    } else if isErrSignatureDoesNotMatch(&err) {
        anyhow::Error::new(errTierInvalidCredentials.clone())
    } else {
        anyhow::Error::new(tierPermErr { Op: tierGet, Err: err })
    }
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
    err.chain().any(|e| s3lite_errkit::find::<_, tierPermErr>(&e).is_some())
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

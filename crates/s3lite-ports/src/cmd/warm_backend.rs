//! PORT OF go-src/cmd/warm-backend.go (159 lines): the WarmBackend port and the probe that checks a tier's privileges.
//! `newWarmBackend`, which instantiates the concrete tier adapters, stays in the root crate.
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::ports::storage::StorageAPI;
use s3lite_types::cmd::{BackendDown, HTTPRangeSpecMethods, is_err_bucket_not_found, is_err_signature_does_not_match};
use s3lite_types::prelude::Result;
use s3lite_types::reloc::usage::AdminError;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::sync::LazyLock;

/// WarmBackendGetOpts is used to express byte ranges within an object. The zero
/// value represents the entire byte range of an object.
#[derive(Clone, Default)]
pub struct WarmBackendGetOpts {
    pub start_offset: i64,
    pub length: i64,
}

pub use crate::ports::tier::WarmBackend;

// error returned when remote tier bucket is not found
pub static ERR_TIER_BUCKET_NOT_FOUND: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    code: "XMinioAdminTierBucketNotFound".to_string(),
    message: "Remote tier bucket not found".to_string(),
    status_code: 400,
});
// error returned when remote tier credentials are invalid.
pub static ERR_TIER_INVALID_CREDENTIALS: LazyLock<AdminError> = LazyLock::new(|| AdminError {
    code: "XMinioAdminTierInvalidCredentials".to_string(),
    message: "Invalid remote tier credentials".to_string(),
    status_code: 400,
});

pub const PROBE_OBJECT: &str = "probeobject";

/// checkWarmBackend checks if tier config credentials have sufficient privileges
/// to perform all operations defined in the WarmBackend interface.
///
/// The probe object is removed again whenever the put succeeded, also when the get fails (upstream leaves it behind
/// on the tier in that case). The removal after a failed get is best effort: the error of the get is the one reported.
pub async fn check_warm_backend(w: &dyn WarmBackend) -> Result<()> {
    let remote_version_i_dv = match w.put(PROBE_OBJECT, Box::new(std::io::Cursor::new(b"s3.lite!".to_vec())), 5).await {
        Ok(version_id) => version_id,
        Err(error) => return Err(probe_error(error, TIER_PUT)),
    };
    match w.get_value(PROBE_OBJECT, RemoteVersionID(String::new()), WarmBackendGetOpts::default()).await {
        Ok(mut reader) => {
            // xhttp.DrainBody(r): discard remaining bytes, then drop (close).
            let _ = tokio::io::copy(&mut reader, &mut tokio::io::sink()).await;
        }
        Err(error) => {
            if s3lite_errkit::find::<_, BackendDown>(&error).is_none() {
                // The put went through: do not leave the probe object on the tier.
                let _ = w.remove_entries(PROBE_OBJECT, remote_version_i_dv).await;
            }
            return Err(probe_get_error(error));
        }
    }
    match w.remove_entries(PROBE_OBJECT, remote_version_i_dv).await {
        Ok(()) => Ok(()),
        Err(error) => Err(probe_error(error, TIER_DELETE)),
    }
}

// probeError maps a failed probe operation: a down backend is reported as is, anything else as missing privileges.
fn probe_error(err: anyhow::Error, op: TierOp) -> anyhow::Error {
    if s3lite_errkit::find::<_, BackendDown>(&err).is_some() {
        return err;
    }
    anyhow::Error::new(TierPermErr { op: op, err: err })
}

// probeGetError is probeError for the get, which also tells a missing bucket and bad credentials apart.
fn probe_get_error(err: anyhow::Error) -> anyhow::Error {
    if s3lite_errkit::find::<_, BackendDown>(&err).is_some() {
        err
    } else if is_err_bucket_not_found(&err) {
        anyhow::Error::new(ERR_TIER_BUCKET_NOT_FOUND.clone())
    } else if is_err_signature_does_not_match(&err) {
        anyhow::Error::new(ERR_TIER_INVALID_CREDENTIALS.clone())
    } else {
        anyhow::Error::new(TierPermErr { op: TIER_GET, err: err })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct TierOp(pub u8);

// _ tierOp = iota
pub const TIER_GET: TierOp = TierOp(1);
pub const TIER_PUT: TierOp = TierOp(2);
pub const TIER_DELETE: TierOp = TierOp(3);

impl TierOp {
    pub fn string(&self) -> String {
        match *self {
            TIER_GET => return "GET".to_string(),
            TIER_PUT => return "PUT".to_string(),
            TIER_DELETE => return "DELETE".to_string(),
            _ => {}
        }
        "UNKNOWN".to_string()
    }
}

impl std::fmt::Display for TierOp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}

#[derive(Debug)]
pub struct TierPermErr {
    pub op: TierOp,
    pub err: anyhow::Error,
}

impl TierPermErr {
    pub fn error(&self) -> String {
        format!("failed to perform {}: {}", self.op, self.err)
    }
}

impl std::fmt::Display for TierPermErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}

impl std::error::Error for TierPermErr {}

pub fn err_is_tier_perm_error(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| s3lite_errkit::find::<_, TierPermErr>(&cause).is_some())
}

/// remoteVersionID represents the version id of an object in the remote tier.
/// Its usage is remote tier cloud implementation specific.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteVersionID(pub String);

impl std::fmt::Display for RemoteVersionID {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

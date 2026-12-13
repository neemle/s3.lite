//! Removals on a store that is shared with the original server (compatibility profile). The original removes an identity, a
//! group, a policy or a mapping by deleting its object; a tombstone at that place is a record to it, one it reads as a disabled
//! user or cannot use. So there a removal deletes the record, and what the removal has to remember (its revision: an older
//! create, a drive or a peer that missed it must not bring the record back) is kept beside the records, below
//! [`REMOVED_PREFIX`], where the original does not look. The product's own stores keep the tombstone at the record's place.
use s3lite_kernel::domain::kernel::{sysdirs::SysDirs, vendor::Vendor};
use s3lite_time::Timestamp;
use serde_json::{Map, Value};
use s3lite_types::reloc::iam::{IAM_CONFIG_STS_PREFIX, GroupInfo, IamRevision, MappedPolicy, PolicyDoc, UserIdentity, shared_policy_form};
use std::any::Any;

const RECORDS_PREFIX: &str = "config/iam/";
pub(crate) const REMOVED_PREFIX: &str = "config/iam-removed/";

/// Whether the store whose system volume is `sys_dirs` is one the original server reads too.
pub(crate) fn removals_are_real(sys_dirs: &SysDirs) -> bool {
    sys_dirs != &SysDirs::for_vendor(&Vendor::default())
}

/// Where the removal of the record (or of the records below the prefix) `path` is kept; none for what is no IAM record.
pub(crate) fn removed_path(path: &str) -> Option<String> {
    path.strip_prefix(RECORDS_PREFIX).map(|rest| format!("{REMOVED_PREFIX}{rest}"))
}

/// The record path a kept removal is about.
pub(crate) fn record_path(removed: &str) -> String {
    format!("{RECORDS_PREFIX}{}", removed.strip_prefix(REMOVED_PREFIX).unwrap_or(removed))
}

/// Whether the key of the record at `path` is never used again (a token's is not): no record can outdate its removal.
pub(crate) fn key_is_never_reused(path: &str) -> bool {
    path.starts_with(IAM_CONFIG_STS_PREFIX)
}

/// Whether storing `item` removes its record.
pub(crate) fn is_removal(item: &(dyn Any + Send + Sync)) -> bool {
    item.downcast_ref::<UserIdentity>().map(|record| record.deleted)
        .or_else(|| item.downcast_ref::<GroupInfo>().map(|record| record.deleted))
        .or_else(|| item.downcast_ref::<MappedPolicy>().map(|record| record.deleted))
        .or_else(|| item.downcast_ref::<PolicyDoc>().map(|record| record.deleted))
        .unwrap_or(false)
}

/// The bytes to store for the record `item`, serialised as `data`, on a shared volume. A removal is kept beside the records and
/// stays as it is. A live record is written as the original server writes it: without a revocation boundary or an expiry that
/// was never set, without an empty session token, and without the claims its session token holds (a reader takes them from the
/// token). What holds a value the original does not have stays; the original ignores it. A built-in policy is written in
/// the form the original can read.
pub(crate) fn shared_record_form(path: &str, item: &(dyn Any + Send + Sync), data: Vec<u8>) -> serde_json::Result<Vec<u8>> {
    shared_policy_form(path, item, shared_form(item, data)?)
}

fn shared_form(item: &(dyn Any + Send + Sync), data: Vec<u8>) -> serde_json::Result<Vec<u8>> {
    let identity = item.downcast_ref::<UserIdentity>();
    let group = item.downcast_ref::<GroupInfo>();
    if is_removal(item) || (identity.is_none() && group.is_none()) {
        return Ok(data);
    }
    let mut record: Map<String, Value> = serde_json::from_slice(&data)?;
    if identity.map(|record| &record.revoked_before).or_else(|| group.map(|record| &record.revoked_before)).is_some_and(Timestamp::is_zero) {
        record.shift_remove("revokedBefore");
    }
    if let Some(identity) = identity {
        if identity.expires_at.is_zero() {
            record.shift_remove("expiresAt");
        }
        if let Some(Value::Object(credentials)) = record.get_mut("credentials") {
            credentials.shift_remove(if identity.credentials.session_token.is_empty() { "sessionToken" } else { "claims" });
        }
    }
    serde_json::to_vec(&record)
}

/// Whether the kept `removal` is the last word about the record stored as `live` (written at `written`): it is, unless the
/// record is newer, as one the original server created again is. A record without a revision of its own is as old as its file.
pub(crate) fn removal_stands(live: &[u8], written: &Timestamp, removal: &[u8]) -> bool {
    let revision = |data: &[u8]| serde_json::from_slice::<IamRevision>(data).unwrap_or_default().timestamp();
    let mut live_at = revision(live);
    if live_at.is_zero() {
        live_at = written.clone();
    }
    !live_at.is_after(&revision(removal))
}

#[cfg(test)]
#[path = "removed_records_tests.rs"]
mod removed_records_tests;

#[cfg(test)]
#[path = "shared_form_tests.rs"]
mod shared_form_tests;

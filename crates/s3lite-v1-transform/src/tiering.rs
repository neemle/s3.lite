//! The record of data moved to a tier (node 3D sections 2 and 3).

use crate::context;
use crate::entries::{entry, Internal};
use s3lite_stored_model::{Entries, TransformError, Transition};
use uuid::Uuid;
use xxhash_rust::xxh3::xxh3_64;

const STATUS: &str = "transition-status";
const COMPLETE: &str = "complete";
const OBJECT: &str = "transitioned-object";
const VERSION: &str = "transitioned-versionID";
const TIER: &str = "transition-tier";

const DAMAGED: TransformError = TransformError::Damaged("transition");

fn text(value: &[u8]) -> Result<String, TransformError> {
    String::from_utf8(value.to_vec()).map_err(|_| DAMAGED)
}

pub(crate) fn read(stored: &Internal<'_>) -> Result<Option<Transition>, TransformError> {
    if stored.get(STATUS) != Some(COMPLETE.as_bytes()) {
        return Ok(None);
    }
    let named = |name| stored.get(name).ok_or(DAMAGED).and_then(text);
    Ok(Some(Transition {
        object: named(OBJECT)?,
        remote_version: text(stored.get(VERSION).unwrap_or_default())?,
        tier: named(TIER)?,
    }))
}

pub(crate) fn write(prefix: &str, transition: &Transition) -> Entries {
    vec![
        entry(prefix, STATUS, COMPLETE),
        entry(prefix, OBJECT, &transition.object),
        entry(prefix, VERSION, &transition.remote_version),
        entry(prefix, TIER, &transition.tier),
    ]
}

pub(crate) fn remote_object_name(deployment: &str, bucket: &str, id: [u8; 16]) -> String {
    let hashed = context::path(deployment, bucket).unwrap_or_default();
    let id = Uuid::from_bytes(id).hyphenated().to_string();
    format!("{:x}/{}/{}/{id}", xxh3_64(hashed.as_bytes()), &id[..2], &id[2..4])
}

pub(crate) fn remote_key(tier_prefix: &str, name: &str) -> String {
    match tier_prefix.trim_end_matches('/') {
        "" => name.to_string(),
        prefix => format!("{prefix}/{name}"),
    }
}

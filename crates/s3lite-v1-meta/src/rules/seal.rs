use s3lite_stored_model::{
    DeleteMarker, Entries, MetadataError, ObjectVersion, ShardCounts, Version, VersionEntry, VersionFlags,
};

use super::{fingerprint, validity};
use crate::naming::V1Naming;

const NEVER_STORED: [&str; 4] = ["tier-free-versionID", "tier-free-marker", "healing", "data-mov"];
const STORAGE_CLASS: &[u8] = b"x-amz-storage-class";
const DEFAULT_CLASS: &[u8] = b"STANDARD";
const RESTORE: &[u8] = b"x-amz-restore";
const RESTORED: [&[u8]; 2] = [b"ongoing-request=\"false\"", b"ongoing-request=false"];

fn split(naming: &V1Naming, object: &mut ObjectVersion) {
    let Some(user) = object.user.as_mut() else {
        return;
    };
    let (internal, plain): (Entries, Entries) = user.drain(..).partition(|(key, _)| naming.is_internal(key));
    *user = plain;
    if !internal.is_empty() {
        object.system.get_or_insert_default().extend(internal);
    }
}

fn drop_unstored(naming: &V1Naming, object: &mut ObjectVersion) {
    if let Some(system) = object.system.as_mut() {
        system.retain(|(key, _)| !NEVER_STORED.iter().any(|name| naming.is(key, name)));
    }
    if let Some(user) = object.user.as_mut() {
        user.retain(|(key, value)| !(key.eq_ignore_ascii_case(STORAGE_CLASS) && value == DEFAULT_CLASS));
    }
}

fn restored(object: &ObjectVersion) -> bool {
    let user = object.user.iter().flatten();
    let mut states = user.filter(|(key, _)| key.eq_ignore_ascii_case(RESTORE));
    states.any(|(_, value)| RESTORED.iter().any(|state| value.starts_with(state)))
}

fn data_on_drive(naming: &V1Naming, object: &ObjectVersion) -> bool {
    let system = object.system.as_deref().unwrap_or_default();
    let status = naming.find(system, "transition-status");
    !status.is_some_and(|(_, value)| value == b"complete") || restored(object)
}

fn flags(naming: &V1Naming, version: &Version) -> VersionFlags {
    let system = version.system();
    VersionFlags {
        free_version: naming.find(system, "free-version").is_some(),
        data_on_drive: matches!(version, Version::Object(object) if data_on_drive(naming, object)),
        inline_data: naming.find(system, "inline-data").is_some(),
    }
}

fn sealed_object(naming: &V1Naming, mut object: Box<ObjectVersion>) -> Result<(Version, [u8; 4]), MetadataError> {
    split(naming, &mut object);
    drop_unstored(naming, &mut object);
    validity::object(&object)?;
    let digest = fingerprint::object(&object);
    Ok((Version::Object(object), digest))
}

fn sealed_marker(marker: DeleteMarker) -> Result<(Version, [u8; 4]), MetadataError> {
    validity::modified(marker.modified_ns)?;
    let digest = fingerprint::marker(&marker);
    Ok((Version::DeleteMarker(marker), digest))
}

pub(crate) fn seal(naming: &V1Naming, version: Version, writer_stamp: u64) -> Result<VersionEntry, MetadataError> {
    let (version, fingerprint) = match version {
        Version::Object(object) => sealed_object(naming, object)?,
        Version::DeleteMarker(marker) => sealed_marker(marker)?,
        Version::Legacy(_) => return Err(MetadataError::OlderForm),
        Version::Unreadable(unreadable) => return Err(unreadable.reason),
    };
    let flags = flags(naming, &version);
    let shards = match &version {
        Version::Object(object) => {
            ShardCounts { parity: object.erasure.parity_shards, data: object.erasure.data_shards }
        }
        _ => ShardCounts::default(),
    };
    Ok(VersionEntry { version, fingerprint, flags, shards, writer_stamp, carried: None })
}

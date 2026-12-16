use s3lite_stored_model::{
    DeleteMarker, Entries, Listed, MetadataError, ObjectVersion, ShardCounts, Version, VersionEntry,
};

use super::{fingerprint, flags, rename, validity};
use crate::naming::V1Naming;

const NEVER_STORED: [&str; 4] = ["tier-free-versionID", "tier-free-marker", "healing", "data-mov"];

#[derive(Debug, Clone, Copy)]
pub(crate) struct Sealer<'format> {
    pub(crate) naming: &'format V1Naming,
    pub(crate) now_ns: i64,
}

fn split(naming: &V1Naming, object: &mut ObjectVersion) {
    let user = object.user.get_or_insert_default();
    let (internal, plain): (Entries, Entries) = user.drain(..).partition(|(key, _)| naming.is_internal(key));
    *user = plain;
    object.system.get_or_insert_default().extend(internal);
}

fn prepared_object(naming: &V1Naming, mut object: Box<ObjectVersion>) -> Result<Version, MetadataError> {
    split(naming, &mut object);
    let system = object.system.get_or_insert_default();
    system.retain(|(key, _)| !NEVER_STORED.iter().any(|name| naming.is(key, name)));
    rename::keys(system, |key| naming.write_spelling(key));
    rename::keys(object.user.get_or_insert_default(), |key| naming.write_spelling(key));
    validity::normalise_etags(&mut object.parts);
    validity::object(&object)?;
    Ok(Version::Object(object))
}

fn prepared_marker(naming: &V1Naming, mut marker: DeleteMarker) -> Result<Version, MetadataError> {
    validity::modified(marker.modified_ns)?;
    if let Some(system) = marker.system.as_mut() {
        rename::keys(system, |key| naming.write_spelling(key));
    }
    Ok(Version::DeleteMarker(marker))
}

fn shards(version: &Version) -> ShardCounts {
    match version {
        Version::Object(object) => ShardCounts {
            parity: object.erasure.parity_shards,
            data: object.erasure.data_shards,
        },
        _ => ShardCounts::default(),
    }
}

impl Sealer<'_> {
    pub(crate) fn seal(self, version: Version, writer_stamp: u64) -> Result<VersionEntry, MetadataError> {
        let prepared = match version {
            Version::Object(object) => prepared_object(self.naming, object)?,
            Version::DeleteMarker(marker) => prepared_marker(self.naming, marker)?,
            Version::Legacy(_) => return Err(MetadataError::OlderForm),
            Version::Unreadable(unreadable) => return Err(unreadable.reason.clone()),
        };
        Ok(self.stamped(prepared, writer_stamp))
    }

    pub(crate) fn stamped(self, version: Version, writer_stamp: u64) -> VersionEntry {
        let fingerprint = fingerprint::of(&version);
        let flags = flags::of(self.naming, &version, self.now_ns);
        let shards = shards(&version);
        VersionEntry {
            listed: Listed::of(&version),
            version,
            fingerprint,
            flags,
            shards,
            writer_stamp,
            carried: None,
        }
    }
}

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

/// An object whose entries are sorted already: its keys in the spelling the drive writes, its values checked.
fn respelled(naming: &V1Naming, mut object: Box<ObjectVersion>) -> Result<Version, MetadataError> {
    for entries in [object.system.as_mut(), object.user.as_mut()].into_iter().flatten() {
        rename::keys(entries, |key| naming.write_spelling(key));
    }
    validity::normalise_etags(&mut object.parts);
    validity::object(&object)?;
    Ok(Version::Object(object))
}

fn prepared_object(naming: &V1Naming, mut object: Box<ObjectVersion>) -> Result<Version, MetadataError> {
    validity::normalise_etags(&mut object.parts);
    validity::columns(&object.parts)?;
    validity::modified(object.modified_ns)?;
    split(naming, &mut object);
    let system = object.system.get_or_insert_default();
    system.retain(|(key, _)| !NEVER_STORED.iter().any(|name| naming.is(key, name)));
    respelled(naming, object)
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
            parity: object.erasure.parity_shards as u8,
            data: object.erasure.data_shards as u8,
        },
        _ => ShardCounts::default(),
    }
}

type Preparing = fn(&V1Naming, Box<ObjectVersion>) -> Result<Version, MetadataError>;

impl Sealer<'_> {
    fn finished(self, version: Version, writer_stamp: u64, object: Preparing) -> Result<VersionEntry, MetadataError> {
        let prepared = match version {
            Version::Object(value) => object(self.naming, value)?,
            Version::DeleteMarker(marker) => prepared_marker(self.naming, marker)?,
            Version::Legacy(_) => return Err(MetadataError::OlderForm),
            Version::Unreadable(unreadable) => return Err(unreadable.reason.clone()),
        };
        Ok(self.stamped(prepared, writer_stamp))
    }

    pub(crate) fn seal(self, version: Version, writer_stamp: u64) -> Result<VersionEntry, MetadataError> {
        self.finished(version, writer_stamp, prepared_object)
    }

    /// The entry of a version whose entries a write has sorted into system and user ones itself: nothing moves between
    /// them and no entry is dropped, only the keys are spelled as the drive writes them.
    pub(crate) fn rewrite(self, version: Version, writer_stamp: u64) -> Result<VersionEntry, MetadataError> {
        self.finished(version, writer_stamp, respelled)
    }

    /// The entry of an object a delete changed where it stands: its keys spelled as the drive writes them and nothing else
    /// checked, as the server does not check a version it updates.
    pub(crate) fn changed_object(self, mut object: Box<ObjectVersion>, writer_stamp: u64) -> VersionEntry {
        let spelled = object.system.iter_mut().chain(object.user.iter_mut());
        spelled.for_each(|entries| rename::keys(entries, |key| self.naming.write_spelling(key)));
        self.stamped(Version::Object(object), writer_stamp)
    }

    /// The entry of a delete marker a delete changed where it stands, or made to keep the place of tiered content.
    pub(crate) fn changed_marker(self, mut marker: DeleteMarker, writer_stamp: u64) -> VersionEntry {
        let spelled = marker.system.iter_mut();
        spelled.for_each(|entries| rename::keys(entries, |key| self.naming.write_spelling(key)));
        self.stamped(Version::DeleteMarker(marker), writer_stamp)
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

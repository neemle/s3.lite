use s3lite_stored_model::{Listed, MetadataError, UnreadableVersion, Version, VersionEntry, VersionId, VersionKind};

use crate::body;
use crate::naming::V1Naming;
use crate::rules::rank::{Header, kind_code};
use crate::rules::{rename, validity};
use crate::rules::seal::Sealer;
use crate::rules::upgrade::{self, Loaded};

const KINDS: [VersionKind; 3] = [VersionKind::Object, VersionKind::DeleteMarker, VersionKind::Legacy];

fn listed(header: &Header) -> Result<Listed, MetadataError> {
    let kind = KINDS.into_iter().find(|kind| kind_code(*kind) == header.kind);
    let kind = kind.ok_or(MetadataError::Corrupt("type"))?;
    Ok(Listed {
        id: VersionId(header.id),
        modified_ns: header.modified_ns,
        kind,
    })
}

pub(super) fn presented(naming: &V1Naming, mut entry: VersionEntry, record: &[u8]) -> VersionEntry {
    rename::decoded(naming, &mut entry.version);
    let rewritten = body::encode(&entry.version, entry.writer_stamp);
    entry.carried = (rewritten != record).then(|| record.to_vec());
    entry
}

fn unreadable(header: &Header, listed: Listed, record: &[u8], reason: MetadataError) -> VersionEntry {
    let version = Version::Unreadable(UnreadableVersion {
        id: listed.id,
        modified_ns: listed.modified_ns,
        kind: listed.kind,
        reason,
        body: record.to_vec(),
    });
    let Header {
        fingerprint,
        flags,
        shards,
        ..
    } = *header;
    VersionEntry {
        listed,
        version,
        fingerprint,
        flags,
        shards,
        writer_stamp: 0,
        carried: None,
    }
}

fn converted(sealer: &Sealer<'_>, version: Version, stamp: u64) -> Result<VersionEntry, MetadataError> {
    sealer.rewrite(version, stamp).map(|entry| {
        let written = body::encode(&entry.version, stamp);
        presented(sealer.naming, entry, &written)
    })
}

fn readable(
    sealer: &Sealer<'_>,
    header: Header,
    listed: Listed,
    loaded: &Loaded<'_>,
    mut version: Version,
) -> Result<VersionEntry, MetadataError> {
    let marker = listed.kind == VersionKind::DeleteMarker;
    if marker && loaded.metadata_version < 2 && version.kind() != listed.kind {
        return Err(MetadataError::Corrupt("header"));
    }
    if upgrade::apply(sealer.naming, loaded, &mut version) {
        return converted(sealer, version, loaded.stamp);
    }
    let Header {
        fingerprint,
        flags,
        shards,
        ..
    } = header;
    let entry = VersionEntry {
        listed,
        version,
        fingerprint,
        flags,
        shards,
        writer_stamp: loaded.stamp,
        carried: None,
    };
    Ok(presented(sealer.naming, entry, loaded.record))
}

/// The version a body holds. What the server refuses is refused with its error.
fn decoded(naming: &V1Naming, record: &[u8]) -> Result<(Version, u64), MetadataError> {
    let read = body::decode(record);
    body::check(record, naming.legacy_section()).map_err(|error| MetadataError::Refused(error.to_string()))?;
    read
}

pub(super) fn read(
    sealer: &Sealer<'_>,
    header: Header,
    record: &[u8],
    metadata_version: u64,
) -> Result<VersionEntry, MetadataError> {
    let listed = listed(&header)?;
    match decoded(sealer.naming, record) {
        Ok((version, stamp)) => {
            let loaded = Loaded {
                kind: listed.kind,
                stamp,
                metadata_version,
                record,
            };
            readable(sealer, header, listed, &loaded, version)
        }
        Err(reason) => Ok(unreadable(&header, listed, record, reason)),
    }
}

fn unchanged(naming: &V1Naming, entry: &VersionEntry, record: &[u8]) -> bool {
    body::decode_unchecked(record).is_ok_and(|(mut version, stamp)| {
        let mut timed = version.clone();
        upgrade::times(naming, &mut timed);
        rename::decoded(naming, &mut version);
        rename::decoded(naming, &mut timed);
        stamp == entry.writer_stamp && (version == entry.version || timed == entry.version)
    })
}

pub(crate) fn body_of(naming: &V1Naming, entry: &VersionEntry) -> Vec<u8> {
    match entry.carried.as_ref().filter(|record| unchanged(naming, entry, record)) {
        Some(record) => record.clone(),
        None => body::encode(&entry.version, entry.writer_stamp),
    }
}

/// Reads again the versions that were refused only for what a version is held to when it is written (a negative size of a
/// part, or the counts of its shards): the server reads them, and a delete has nothing to do with either. The bytes of the
/// version stay as they were.
pub(crate) fn admitted(naming: &V1Naming, entries: &mut [VersionEntry]) {
    for entry in entries {
        let body = match &entry.version {
            Version::Unreadable(unreadable) if validity::is_guard(&unreadable.reason) => {
                unreadable.body.clone()
            }
            _ => continue,
        };
        // the body was refused for the guard alone, so it reads; were it not, the entry stays as it is
        let read = body::decode_unchecked(&body).ok().map(|(version, stamp)| {
            presented(naming, VersionEntry { version, writer_stamp: stamp, ..entry.clone() }, &body)
        });
        *entry = read.unwrap_or(entry.clone());
    }
}

/// The entry of a body of an older container that is read as it stands but for the guard on the sizes of its parts: the
/// same entry that a body of the current container with that fault makes, which a delete reads again with `admitted`.
pub(super) fn guarded(entry: &VersionEntry, record: &[u8], reason: MetadataError) -> VersionEntry {
    unreadable(&Header::of(entry), entry.listed, record, reason)
}

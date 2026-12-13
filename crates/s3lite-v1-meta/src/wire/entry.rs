use s3lite_stored_model::{Listed, MetadataError, UnreadableVersion, Version, VersionEntry, VersionId, VersionKind};

use crate::body;
use crate::rules::rank::{Header, kind_code};
use crate::rules::seal::Sealer;
use crate::rules::upgrade;

const KINDS: [VersionKind; 3] = [VersionKind::Object, VersionKind::DeleteMarker, VersionKind::Legacy];

fn matching(header: &Header, record: &[u8]) -> Result<(Version, u64), MetadataError> {
    let (version, writer_stamp) = body::decode(record)?;
    let agrees = header.kind == kind_code(version.kind())
        && header.id == version.id().0
        && header.modified_ns == version.modified_ns();
    if agrees {
        Ok((version, writer_stamp))
    } else {
        Err(MetadataError::Corrupt("header"))
    }
}

fn unreadable(header: &Header, record: &[u8], reason: MetadataError) -> Result<Version, MetadataError> {
    let kind = KINDS.into_iter().find(|kind| kind_code(*kind) == header.kind);
    Ok(Version::Unreadable(UnreadableVersion {
        id: VersionId(header.id),
        modified_ns: header.modified_ns,
        kind: kind.ok_or(MetadataError::Corrupt("type"))?,
        reason,
        body: record.to_vec(),
    }))
}

pub(super) fn carried(version: &Version, writer_stamp: u64, record: &[u8]) -> Option<Vec<u8>> {
    let rewritten = body::encode(version, writer_stamp);
    (rewritten != record).then(|| record.to_vec())
}

fn stored(header: Header, version: Version, writer_stamp: u64, record: &[u8]) -> VersionEntry {
    let carried = carried(&version, writer_stamp, record);
    let Header {
        fingerprint,
        flags,
        shards,
        ..
    } = header;
    VersionEntry {
        listed: Listed::of(&version),
        version,
        fingerprint,
        flags,
        shards,
        writer_stamp,
        carried,
    }
}

pub(super) fn read(
    sealer: &Sealer<'_>,
    header: Header,
    record: &[u8],
    metadata_version: u64,
) -> Result<VersionEntry, MetadataError> {
    let (mut version, writer_stamp) = match matching(&header, record) {
        Ok(found) => found,
        Err(reason) => return Ok(stored(header, unreadable(&header, record, reason)?, 0, record)),
    };
    if upgrade::apply(sealer.naming, &mut version, writer_stamp, metadata_version) {
        return sealer.seal(version, writer_stamp);
    }
    Ok(stored(header, version, writer_stamp, record))
}

pub(super) fn body_of(entry: &VersionEntry) -> Vec<u8> {
    let unchanged = |record: &&Vec<u8>| {
        body::decode(record).is_ok_and(|(version, stamp)| version == entry.version && stamp == entry.writer_stamp)
    };
    match entry.carried.as_ref().filter(unchanged) {
        Some(record) => record.clone(),
        None => body::encode(&entry.version, entry.writer_stamp),
    }
}

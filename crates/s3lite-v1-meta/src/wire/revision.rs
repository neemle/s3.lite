use s3lite_stored_model::{Revision, ShardCounts, Version, VersionEntry, VersionId};
use s3lite_types::cmd::{XL_META_VERSION, XlMetaV2ShallowVersion, XlMetaV2VersionHeader, version_revision};

use super::{entry, header};
use crate::body;
use crate::naming::V1Naming;
use crate::rules::rank::Header;

/// The bytes the server hashes the version from: the version as the server reads it, which is the entry as it stands. The
/// bytes a version of an older record carries are of the form it was stored in, and the server reads those as that form
/// says (a marker of the first forms has the times of its replication in UTC) before it hashes; the entry has them so
/// already, and is written as the current form is.
fn read_as_current(naming: &V1Naming, version: &VersionEntry) -> Vec<u8> {
    match &version.version {
        Version::Object(_) | Version::DeleteMarker(_) => body::encode(&version.version, version.writer_stamp),
        Version::Legacy(_) | Version::Unreadable(_) => entry::body_of(naming, version),
    }
}

/// The revision the server tells the version apart by: its header and the digest of its bytes, found by the server's own
/// code from the header the entry is listed under and the bytes it is read as.
pub(crate) fn of(naming: &V1Naming, version: &VersionEntry) -> Revision {
    let mut listed = XlMetaV2VersionHeader::default();
    // the header is the one the container writes, which the server reads back whole
    listed.unmarshal_msg(&header::encode(&Header::of(version))).ok();
    let shallow = XlMetaV2ShallowVersion {
        header: listed,
        meta: read_as_current(naming, version),
    };
    let key = version_revision(&shallow, XL_META_VERSION);
    Revision {
        id: VersionId(key.header.version_id),
        modified_ns: key.header.mod_time,
        kind: key.header.type_.0,
        fingerprint: key.header.signature,
        flags: key.header.flags.0,
        shards: ShardCounts {
            parity: key.header.ec_n,
            data: key.header.ec_m,
        },
        digest: key.digest,
    }
}

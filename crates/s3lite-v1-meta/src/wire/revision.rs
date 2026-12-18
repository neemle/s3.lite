use s3lite_stored_model::{Revision, ShardCounts, VersionEntry, VersionId};
use s3lite_types::cmd::{XL_META_VERSION, XlMetaV2ShallowVersion, XlMetaV2VersionHeader, version_revision};

use super::{entry, header};
use crate::naming::V1Naming;
use crate::rules::rank::Header;

/// The revision the server tells the version apart by: its header and the digest of its bytes, found by the server's own
/// code from the header the entry is listed under and the bytes it is written as.
pub(crate) fn of(naming: &V1Naming, version: &VersionEntry) -> Revision {
    let mut listed = XlMetaV2VersionHeader::default();
    // the header is the one the container writes, which the server reads back whole
    listed.unmarshal_msg(&header::encode(&Header::of(version))).ok();
    let shallow = XlMetaV2ShallowVersion {
        header: listed,
        meta: entry::body_of(naming, version),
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

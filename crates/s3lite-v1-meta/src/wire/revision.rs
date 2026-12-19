use s3lite_stored_model::{Revision, ShardCounts, Version, VersionEntry, VersionId};
use s3lite_types::cmd::{XL_META_VERSION, XlMetaV2ShallowVersion, XlMetaV2VersionHeader, version_revision};

use super::container::Held;
use super::{entry, header};
use crate::body;
use crate::naming::V1Naming;
use crate::rules::rank::Header;
use crate::rules::upgrade;

/// The revision the server finds from the bytes `meta`, read as the form `meta_v` says, of the version listed as the entry is:
/// found by the server's own code from the header the entry is listed under.
fn found(version: &VersionEntry, meta: Vec<u8>, meta_v: u8) -> Revision {
    let mut listed = XlMetaV2VersionHeader::default();
    // the header is the one the container writes, which the server reads back whole
    listed.unmarshal_msg(&header::encode(&Header::of(version))).ok();
    let shallow = XlMetaV2ShallowVersion { header: listed, meta };
    let key = version_revision(&shallow, meta_v);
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

/// The revision the server tells the version apart by: its header and the digest of its bytes as the server holds them, which
/// are the bytes it was read from (with the keys it was stored with) while the entry is as it was read.
pub(crate) fn of(naming: &V1Naming, version: &VersionEntry) -> Revision {
    found(version, read_as_current(naming, version), XL_META_VERSION)
}

/// The revision of a version of a record the server holds as `held` says. The loader of an older container keeps the bytes
/// of the version as they were read, and the server reads them as the first form when it hashes them: the first spelling of
/// a time it finds is the one it turns to UTC. An indexed record of the first forms is written again when it is loaded, with
/// the first spelling converted and the keys named as the server names them, and is read as the first form once more: the
/// spelling that wins by then is converted too.
pub(crate) fn of_loaded(naming: &V1Naming, version: &VersionEntry, held: Held) -> Revision {
    match held {
        Held::Raw => found(version, entry::body_of(naming, version), 1),
        Held::Indexed(bodies) => {
            let mut again = version.clone();
            if bodies < 2 && upgrade::reloaded(naming, &mut again) {
                // written again by the server, and so held as the entry is
                again.carried = None;
                return of(naming, &again);
            }
            // the server keeps the bytes of the version as they were read and hashes those: the keys are the ones it was
            // stored with, not the ones the codec reads it with
            found(version, entry::body_of(naming, version), XL_META_VERSION)
        }
    }
}

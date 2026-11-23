use crate::erasure::ErasureObjects;
use s3lite_erasure::cmd::object_quorum_from_meta;
use s3lite_ports::ports::object::ObjectRef;
use s3lite_service_core::cmd::BucketConfigUpdates;
use s3lite_service_core::cmd::hub_ports::ReplicationStatsUpdates;
use s3lite_types::cmd::{
    DELETE_TYPE, LEGACY_TYPE, OBJECT_TYPE, XL_FLAG_USES_DATA_DIR, XlFlags, XlMetaV1Object,
    XlMetaV2DeleteMarker, XlMetaV2Object, XlMetaV2ShallowVersion, XlMetaV2Version,
    XlMetaV2VersionHeader,
};
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use s3lite_service_core::prelude::Error;
use std::collections::HashMap;
use sha2::{Digest, Sha256};
use s3lite_ctx::Ctx;

// revisionKey identifies a revision of a version: its header and a strong
// digest of its metadata. The header Signature is a 32-bit fold of weak
// hashes; two revisions can share it.
#[derive(Clone, PartialEq, Eq, Hash, Default)]
pub struct RevisionKey {
    pub header: XlMetaV2VersionHeader,
    pub digest: [u8; 32], // sha256.Size
}

impl RevisionKey {
    // The header that the current release computes from the metadata of the version.
    fn header_from_version(&mut self, version: &XlMetaV2Version) {
        if version.type_ == LEGACY_TYPE {
            let length = self.header.signature.len();
            self.header.signature.copy_from_slice(&self.digest[..length]);
        } else if version.type_ == OBJECT_TYPE {
            let object = version.object_v2.as_ref().unwrap();
            self.header.signature = object.signature();
            self.header.ec_n = object.erasure_n as u8;
            self.header.ec_m = object.erasure_m as u8;
            self.header.flags = self.header.flags & XlFlags(!XL_FLAG_USES_DATA_DIR.0);
        }
    }
}

// VersionQuorum derives the read quorum of the metadata of a version of one object on the drives of a set.
pub struct VersionQuorum<'a> {
    pub erasure: &'a ErasureObjects,
    pub ctx: &'a Ctx,
    pub object: ObjectRef<'a>,
    pub drive_count: usize,
}

impl VersionQuorum<'_> {
    // versionReadQuorum returns the read quorum of the metadata of ver, as
    // objectQuorumFromMeta derives it when all drives of the set hold it, or
    // more than the drives when its metadata cannot be read. No drive has an error.
    pub fn read_quorum(&self, ver: &XlMetaV2ShallowVersion, meta_v: u8) -> usize {
        let unreadable = self.drive_count + 1;
        let mut version = XlMetaV2Version::default();
        if version.unmarshal_v(meta_v, &ver.meta).is_err() {
            return unreadable;
        }
        let Ok(file_info) = version.to_file_info(self.object.bucket, self.object.object, false) else {
            return unreadable;
        };
        let metas = vec![file_info; self.drive_count];
        let mut errs: Vec<Option<Error>> = (0..self.drive_count).map(|_| None).collect();
        match object_quorum_from_meta(self.ctx, &metas, &mut errs, self.erasure.default_parity_count as i64) {
            Ok((read_quorum, _)) => read_quorum as usize,
            Err(_) => unreadable,
        }
    }
}

// versionRevision returns the revision of ver, whose metadata is encoded as
// metaV describes. As Signature does, it leaves out the fields that differ
// between the drives of one write: the erasure index, empty part lists and,
// for legacy versions, the release and the per-shard checksums. The digest
// input is canonical: each map, including the part checksums of a legacy
// version, is its own section with its entry count and sorted,
// length-prefixed entries, since msgp encodes maps in iteration order and an
// entry must not move between maps unnoticed.
//
// A drive holds the header that the release which wrote the version there
// stored, and a heal writes the one of its own release: headers from before
// RELEASE.2024-04-28 carry no erasure coding, and the signature counted
// empty part ETags until RELEASE.2022-01-25. Reads and heal take such drives
// for one version (matchesNotStrict), and nothing rewrites them. The key has
// both as the current release computes them from the metadata, so that the
// header of a version it wrote stays as stored, except UsesDataDir, which can
// change solely because a restored copy expired before healing. The signature
// also orders versions of one time in the merge. The signature of a legacy version is
// over its per-shard checksums; the key has one from the digest.
pub fn version_revision(ver: &XlMetaV2ShallowVersion, meta_v: u8) -> RevisionKey {
    let mut key = RevisionKey { header: ver.header.clone(), digest: [0u8; 32] };
    let mut version = XlMetaV2Version::default();
    if version.unmarshal_v(meta_v, &ver.meta).is_ok()
        && let Some(digest) = RevisionDigest::of_version(&version)
    {
        key.digest = digest.finish();
        key.header_from_version(&version);
        return key;
    }
    // Undecodable metadata only matches the same bytes.
    let mut digest = RevisionDigest::new();
    digest.section("raw", 1);
    digest.write_field(&ver.meta);
    key.digest = digest.finish();
    key
}

// RevisionDigest is the strong digest over the canonical encoding of the metadata of a version.
struct RevisionDigest(Sha256);

impl RevisionDigest {
    fn new() -> RevisionDigest {
        RevisionDigest(Sha256::new())
    }

    fn write_uint(&mut self, value: usize) {
        self.0.update((value as u64).to_le_bytes());
    }

    fn write_field(&mut self, bytes: &[u8]) {
        self.write_uint(bytes.len());
        self.0.update(bytes);
    }

    fn section(&mut self, name: &str, entries: usize) {
        self.write_field(name.as_bytes());
        self.write_uint(entries);
    }

    fn write_strings(&mut self, name: &str, map: &HashMap<String, String>) {
        self.section(name, map.len());
        let mut keys: Vec<&String> = map.keys().collect();
        keys.sort();
        for key in keys {
            self.write_field(key.as_bytes());
            self.write_field(map[key].as_bytes());
        }
    }

    fn write_bytes(&mut self, name: &str, map: &HashMap<String, Vec<u8>>) {
        self.section(name, map.len());
        let mut keys: Vec<&String> = map.keys().collect();
        keys.sort();
        for key in keys {
            self.write_field(key.as_bytes());
            self.write_field(&map[key]);
        }
    }

    fn finish(&self) -> [u8; 32] {
        self.0.clone().finalize().into()
    }

    // The digest of a decoded version: its type, its maps and the encoding of the rest of it. None when the
    // version has no content of its type.
    fn of_version(version: &XlMetaV2Version) -> Option<RevisionDigest> {
        let mut digest = RevisionDigest::new();
        digest.section("type", 1);
        digest.write_field(&[version.type_.0 as u8]);
        let encoded = digest.write_content(version)?;
        digest.section("fields", 1);
        digest.write_field(&encoded);
        Some(digest)
    }

    fn write_content(&mut self, version: &XlMetaV2Version) -> Option<Vec<u8>> {
        if version.type_ == OBJECT_TYPE {
            self.write_object(version.object_v2.as_ref()?)
        } else if version.type_ == DELETE_TYPE {
            self.write_delete_marker(version.delete_marker.as_ref()?)
        } else if version.type_ == LEGACY_TYPE {
            self.write_legacy(version.object_v1.as_ref()?)
        } else {
            None
        }
    }

    fn write_object(&mut self, object: &XlMetaV2Object) -> Option<Vec<u8>> {
        let mut content = object.clone();
        content.erasure_index = 0;
        if !content.part_e_tags.iter().any(|tag| !tag.is_empty()) {
            content.part_e_tags = Default::default();
        }
        if content.part_actual_sizes.is_empty() {
            content.part_actual_sizes = Default::default();
        }
        self.write_strings("user", &content.meta_user.iter().map(|(key, value)| (key.clone(), value.clone())).collect());
        self.write_bytes("sys", &content.meta_sys.iter().map(|(key, value)| (key.clone(), value.clone())).collect());
        content.meta_user = Default::default();
        content.meta_sys = Default::default();
        content.marshal_msg(Vec::new()).ok()
    }

    fn write_delete_marker(&mut self, marker: &XlMetaV2DeleteMarker) -> Option<Vec<u8>> {
        let mut content = marker.clone();
        self.write_bytes("sys", &content.meta_sys.iter().map(|(key, value)| (key.clone(), value.clone())).collect());
        content.meta_sys = Default::default();
        content.marshal_msg(Vec::new()).ok()
    }

    fn write_legacy(&mut self, legacy: &XlMetaV1Object) -> Option<Vec<u8>> {
        let mut content = legacy.clone();
        content.erasure.index = 0;
        content.erasure.checksums = Vec::new();
        content.srv.release = "".to_string();
        self.write_strings("meta", content.meta.as_ref().unwrap_or(&HashMap::new()));
        content.meta = None;
        // Part checksums are the only other map: one section per part.
        self.section("parts", content.parts.len());
        for part in &mut content.parts {
            self.write_strings("part-checksums", part.checksums.as_ref().unwrap_or(&HashMap::new()));
            part.checksums = None;
        }
        content.marshal_msg(Vec::new()).ok()
    }
}

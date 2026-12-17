use s3lite_kernel::domain::kernel::metaprefix::{has_internal_prefix_longer, to_logical};
use s3lite_msgp::wire_string_to_bytes;
use s3lite_stored_model::{
    ChecksumAlgorithm, CodingAlgorithm, DataDirId, Entries, Erasure, MetadataError, ObjectVersion, Parts, VersionId,
};
use s3lite_types::cmd::{
    ErasureInfo, FileInfo, META_TIER_NAME, META_TIER_OBJ_NAME, META_TIER_STATUS, META_TIER_VERSION_ID, ObjectPartInfo,
};
use s3lite_types::reloc::erasure::{TIER_FV_MARKER, TIER_FVID, X_SRV_DATA_MOV, X_SRV_HEALING};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;

use super::entries::put;

/// A count the record stores in one byte; the server would store a larger one that its own readers cannot read back.
fn small(value: usize, what: &'static str) -> Result<u8, MetadataError> {
    u8::try_from(value).map_err(|_| MetadataError::Invalid(what))
}

fn erasure(info: &ErasureInfo) -> Result<Erasure, MetadataError> {
    Ok(Erasure {
        coding: CodingAlgorithm::ReedSolomon,
        checksum: ChecksumAlgorithm::HighwayStreaming,
        data_shards: small(info.data_blocks, "shard counts")?,
        parity_shards: small(info.parity_blocks, "shard counts")?,
        block_size: info.block_size,
        shard_index: small(info.index, "shard index")?,
        distribution: info
            .distribution
            .iter()
            .map(|shard| small(*shard, "distribution"))
            .collect::<Result<_, _>>()?,
    })
}

/// The part columns: tags and indexes only when a part has one, the client sizes always.
fn parts(found: &[ObjectPartInfo]) -> Parts {
    let tagged = found.iter().any(|part| !part.e_tag.is_empty());
    let indexed = found.iter().any(|part| !part.index.is_empty());
    Parts {
        numbers: found.iter().map(|part| i64::try_from(part.number).unwrap_or(i64::MAX)).collect(),
        etags: tagged.then(|| found.iter().map(|part| part.e_tag.clone().into_bytes()).collect()),
        stored_sizes: found.iter().map(|part| part.size).collect(),
        client_sizes: Some(found.iter().map(|part| part.actual_size).collect()),
        indexes: indexed.then(|| found.iter().map(|part| part.index.clone()).collect()),
    }
}

/// The internal entries the server does not keep: they only tell how to make a free version or what a call is for. The
/// server compares the logical (lower-case) spelling of a key with the canonical one of the healing and data-movement
/// names, so those two never match; the comparison is kept as it is, as the bytes of a record are the server's.
fn is_transient(logical: &str) -> bool {
    let reserved = |name: &str| format!("{RESERVED_METADATA_PREFIX_LOWER}{name}");
    let skipped = [reserved(TIER_FVID), reserved(TIER_FV_MARKER), X_SRV_HEALING.clone(), X_SRV_DATA_MOV.clone()];
    skipped.iter().any(|name| name == logical)
}

fn copy_metadata(object: &mut ObjectVersion, info: &FileInfo) {
    for (key, value) in &info.metadata {
        if !has_internal_prefix_longer(key) {
            put(&mut object.user, key.clone().into_bytes(), value.clone().into_bytes());
            continue;
        }
        let logical = to_logical(key);
        if !is_transient(&logical) {
            put(&mut object.system, logical.into_owned().into_bytes(), wire_string_to_bytes(value).into_owned());
        }
    }
}

/// The tiering state and the combined checksum of `info`, as entries of the system metadata.
fn copy_transition(object: &mut ObjectVersion, info: &FileInfo) {
    let tiers = [
        (META_TIER_STATUS.as_str(), &info.transition_status),
        (META_TIER_OBJ_NAME.as_str(), &info.transitioned_obj_name),
        (META_TIER_VERSION_ID.as_str(), &info.transition_version_id),
        (META_TIER_NAME.as_str(), &info.transition_tier),
    ];
    for (key, value) in tiers.into_iter().filter(|(_, value)| !value.is_empty()) {
        put(&mut object.system, key.as_bytes().to_vec(), value.clone().into_bytes());
    }
    if let Some(checksum) = info.checksum.as_ref().filter(|checksum| !checksum.is_empty()) {
        let key = format!("{RESERVED_METADATA_PREFIX_LOWER}crc");
        put(&mut object.system, key.into_bytes(), checksum.clone());
    }
}

/// The object version `info` stands for, its entries in the order of the metadata of `info`.
pub(super) fn of(info: &FileInfo, id: [u8; 16], data_dir: [u8; 16]) -> Result<ObjectVersion, MetadataError> {
    let mut object = ObjectVersion {
        id: VersionId(id),
        data_dir: DataDirId(data_dir),
        erasure: erasure(&info.erasure)?,
        parts: parts(&info.parts),
        size: info.size,
        modified_ns: info.mod_time.unix_nanos(),
        system: Some(Entries::new()),
        user: Some(Entries::new()),
    };
    copy_metadata(&mut object, info);
    copy_transition(&mut object, info);
    Ok(object)
}

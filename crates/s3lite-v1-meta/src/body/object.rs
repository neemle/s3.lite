use s3lite_msgp as msgp;
use s3lite_stored_model::{
    ChecksumAlgorithm, CodingAlgorithm, DataDirId, Erasure, MetadataError, ObjectVersion, Parts, VersionId,
};

use super::columns;
use super::values::{append_entries, append_list, list, nullable_entries};
use crate::rules::validity;
use crate::wire::cursor::Cursor;
use crate::wire::fields::Fields;

const REED_SOLOMON: u8 = 1;
const HIGHWAY_STREAMING: u8 = 1;
const KEY_COUNT: u32 = 17;
const KEYS: [&str; 18] = [
    "ID",
    "DDir",
    "EcAlgo",
    "EcM",
    "EcN",
    "EcBSize",
    "EcIndex",
    "EcDist",
    "CSumAlgo",
    "PartNums",
    "PartETags",
    "PartSizes",
    "PartASizes",
    "PartIdx",
    "Size",
    "MTime",
    "MetaSys",
    "MetaUsr",
];

pub(super) type Map<'record> = Fields<'record, 18>;

fn count(cursor: &mut Cursor<'_>) -> Result<usize, MetadataError> {
    usize::try_from(cursor.int()?).map_err(|_| MetadataError::Invalid("shard counts"))
}

fn coding(map: &Map<'_>) -> Result<CodingAlgorithm, MetadataError> {
    match map.read_or_zero(2, Cursor::byte)? {
        REED_SOLOMON => Ok(CodingAlgorithm::ReedSolomon),
        0 => Ok(CodingAlgorithm::Unset),
        _ => Err(MetadataError::Invalid("coding algorithm")),
    }
}

fn checksum(map: &Map<'_>) -> Result<ChecksumAlgorithm, MetadataError> {
    match map.read_or_zero(8, Cursor::byte)? {
        HIGHWAY_STREAMING => Ok(ChecksumAlgorithm::HighwayStreaming),
        0 => Ok(ChecksumAlgorithm::Unset),
        _ => Err(MetadataError::Invalid("checksum algorithm")),
    }
}

fn erasure(map: &Map<'_>) -> Result<Erasure, MetadataError> {
    Ok(Erasure {
        coding: coding(map)?,
        checksum: checksum(map)?,
        data_shards: map.read_or_zero(3, count)?,
        parity_shards: map.read_or_zero(4, count)?,
        block_size: map.read_or_zero(5, Cursor::int)?,
        shard_index: map.read_or_zero(6, count)?,
        distribution: map.read_or_zero(7, |cursor| list(cursor, Cursor::byte))?,
    })
}

fn parts(map: &Map<'_>) -> Result<Parts, MetadataError> {
    let mut parts = columns::decode(map)?;
    validity::normalise_etags(&mut parts);
    Ok(parts)
}

pub(super) fn decode(record: &[u8]) -> Result<ObjectVersion, MetadataError> {
    let object = decode_unchecked(record)?;
    validity::object(&object)?;
    Ok(object)
}

/// The object a body holds, read as the fields say and not held to what an object is written with.
pub(super) fn decode_unchecked(record: &[u8]) -> Result<ObjectVersion, MetadataError> {
    let map = Fields::read(record, &KEYS)?;
    Ok(ObjectVersion {
        id: VersionId(map.read_or_zero(0, Cursor::fixed)?),
        data_dir: DataDirId(map.read_or_zero(1, Cursor::fixed)?),
        erasure: erasure(&map)?,
        parts: parts(&map)?,
        size: map.read_or_zero(14, Cursor::int)?,
        modified_ns: map.read_or_zero(15, Cursor::int)?,
        system: map.read_or_zero(16, |cursor| nullable_entries(cursor, Cursor::binary))?,
        user: map.read_or_zero(17, |cursor| nullable_entries(cursor, Cursor::text))?,
    })
}

fn coding_code(coding: CodingAlgorithm) -> u8 {
    match coding {
        CodingAlgorithm::ReedSolomon => REED_SOLOMON,
        CodingAlgorithm::Unset => 0,
    }
}

fn checksum_code(checksum: ChecksumAlgorithm) -> u8 {
    match checksum {
        ChecksumAlgorithm::HighwayStreaming => HIGHWAY_STREAMING,
        ChecksumAlgorithm::Unset => 0,
    }
}

fn append_layout(out: Vec<u8>, erasure: &Erasure) -> Vec<u8> {
    let out = msgp::append_uint8(msgp::append_string(out, "EcAlgo"), coding_code(erasure.coding));
    let out = msgp::append_int(msgp::append_string(out, "EcM"), erasure.data_shards as i64);
    let out = msgp::append_int(msgp::append_string(out, "EcN"), erasure.parity_shards as i64);
    let out = msgp::append_int64(msgp::append_string(out, "EcBSize"), erasure.block_size);
    let out = msgp::append_int(msgp::append_string(out, "EcIndex"), erasure.shard_index as i64);
    let out = msgp::append_string(out, "EcDist");
    let out = append_list(out, &erasure.distribution, |out, shard| msgp::append_uint8(out, *shard));
    msgp::append_uint8(msgp::append_string(out, "CSumAlgo"), checksum_code(erasure.checksum))
}

pub(crate) fn append(out: Vec<u8>, object: &ObjectVersion) -> Vec<u8> {
    let count = KEY_COUNT + u32::from(object.parts.indexes.is_some());
    let out = msgp::append_map_header(out, count);
    let out = msgp::append_bytes(msgp::append_string(out, "ID"), &object.id.0);
    let out = msgp::append_bytes(msgp::append_string(out, "DDir"), &object.data_dir.0);
    let out = columns::append(append_layout(out, &object.erasure), &object.parts);
    let out = msgp::append_int64(msgp::append_string(out, "Size"), object.size);
    let out = msgp::append_int64(msgp::append_string(out, "MTime"), object.modified_ns);
    let out = append_entries(
        msgp::append_string(out, "MetaSys"),
        object.system.as_ref(),
        msgp::append_bytes,
    );
    append_entries(
        msgp::append_string(out, "MetaUsr"),
        object.user.as_ref(),
        msgp::append_string_from_bytes,
    )
}

use s3lite_msgp as msgp;
use s3lite_stored_model::{
    ChecksumAlgorithm, CodingAlgorithm, DataDirId, Erasure, MetadataError, ObjectVersion, VersionId,
};

use super::columns::{self, Columns};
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

type Map<'record> = Fields<'record, 18>;

fn small(cursor: &mut Cursor<'_>) -> Result<u8, MetadataError> {
    u8::try_from(cursor.int()?).map_err(|_| MetadataError::Invalid("shard counts"))
}

fn erasure(map: &Map<'_>) -> Result<Erasure, MetadataError> {
    if map.required(2)?.byte()? != REED_SOLOMON {
        return Err(MetadataError::Invalid("coding algorithm"));
    }
    if map.required(8)?.byte()? != HIGHWAY_STREAMING {
        return Err(MetadataError::Invalid("checksum algorithm"));
    }
    Ok(Erasure {
        coding: CodingAlgorithm::ReedSolomon,
        checksum: ChecksumAlgorithm::HighwayStreaming,
        data_shards: small(&mut map.required(3)?)?,
        parity_shards: small(&mut map.required(4)?)?,
        block_size: map.required(5)?.int()?,
        shard_index: small(&mut map.required(6)?)?,
        distribution: list(&mut map.required(7)?, Cursor::byte)?,
    })
}

fn part_columns<'record>(map: &Map<'record>) -> Result<Columns<'record>, MetadataError> {
    Ok(Columns {
        numbers: map.required(9)?,
        etags: map.required(10)?,
        stored_sizes: map.required(11)?,
        client_sizes: map.required(12)?,
        indexes: map.optional(13),
    })
}

pub(super) fn decode(record: &[u8]) -> Result<ObjectVersion, MetadataError> {
    let map = Fields::read(record, &KEYS)?;
    let object = ObjectVersion {
        id: VersionId(map.required(0)?.fixed()?),
        data_dir: DataDirId(map.required(1)?.fixed()?),
        erasure: erasure(&map)?,
        parts: columns::decode(part_columns(&map)?)?,
        size: map.required(14)?.int()?,
        modified_ns: map.required(15)?.int()?,
        system: nullable_entries(&mut map.required(16)?, Cursor::binary)?,
        user: nullable_entries(&mut map.required(17)?, Cursor::text)?,
    };
    validity::object(&object)?;
    Ok(object)
}

fn append_layout(out: Vec<u8>, erasure: &Erasure) -> Vec<u8> {
    let out = msgp::append_uint8(msgp::append_string(out, "EcAlgo"), REED_SOLOMON);
    let out = msgp::append_int(msgp::append_string(out, "EcM"), erasure.data_shards.into());
    let out = msgp::append_int(msgp::append_string(out, "EcN"), erasure.parity_shards.into());
    let out = msgp::append_int64(msgp::append_string(out, "EcBSize"), erasure.block_size);
    let out = msgp::append_int(msgp::append_string(out, "EcIndex"), erasure.shard_index.into());
    let out = msgp::append_string(out, "EcDist");
    let out = append_list(out, &erasure.distribution, |out, shard| msgp::append_uint8(out, *shard));
    msgp::append_uint8(msgp::append_string(out, "CSumAlgo"), HIGHWAY_STREAMING)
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

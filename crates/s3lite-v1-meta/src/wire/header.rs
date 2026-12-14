use s3lite_msgp as msgp;
use s3lite_stored_model::{MetadataError, ShardCounts, VersionFlags};

use super::cursor::Cursor;
use crate::rules::rank::{DATA_ON_DRIVE, FREE_VERSION, Header, INLINE_DATA, flag_bits};

const FIELDS: [u32; 3] = [4, 5, 7];
const SIGNED: u64 = 2;
const COUNTED: u64 = 3;

fn flags_of(bits: u8) -> Result<VersionFlags, MetadataError> {
    if bits & !(FREE_VERSION | DATA_ON_DRIVE | INLINE_DATA) != 0 {
        return Err(MetadataError::Corrupt("flags"));
    }
    Ok(VersionFlags {
        free_version: bits & FREE_VERSION != 0,
        data_on_drive: bits & DATA_ON_DRIVE != 0,
        inline_data: bits & INLINE_DATA != 0,
    })
}

fn counts(cursor: &mut Cursor<'_>, form: u64) -> Result<ShardCounts, MetadataError> {
    if form < COUNTED {
        return Ok(ShardCounts::default());
    }
    Ok(ShardCounts {
        parity: cursor.byte()?,
        data: cursor.byte()?,
    })
}

pub(super) fn decode(record: &[u8], form: u64) -> Result<Header, MetadataError> {
    let mut cursor = Cursor::new(record);
    let expected = FIELDS[usize::from(form >= SIGNED) + usize::from(form >= COUNTED)];
    if cursor.array()? != expected {
        return Err(MetadataError::Corrupt("header"));
    }
    let (id, modified_ns) = (cursor.fixed()?, cursor.int()?);
    let fingerprint = if form < SIGNED { [0; 4] } else { cursor.fixed()? };
    let (kind, flags) = (cursor.byte()?, flags_of(cursor.byte()?)?);
    let shards = counts(&mut cursor, form)?;
    cursor.finish()?;
    Ok(Header {
        id,
        modified_ns,
        fingerprint,
        kind,
        flags,
        shards,
    })
}

pub(super) fn encode(header: &Header) -> Vec<u8> {
    let out = msgp::append_array_header(Vec::new(), FIELDS[2]);
    let out = msgp::append_bytes(out, &header.id);
    let out = msgp::append_int64(out, header.modified_ns);
    let out = msgp::append_bytes(out, &header.fingerprint);
    let out = msgp::append_uint8(out, header.kind);
    let out = msgp::append_uint8(out, flag_bits(header.flags));
    msgp::append_uint8(msgp::append_uint8(out, header.shards.parity), header.shards.data)
}

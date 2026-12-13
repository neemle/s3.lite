use s3lite_msgp as msgp;
use s3lite_stored_model::{
    LegacyChecksum, LegacyErasure, LegacyObject, LegacyPart, LegacyTime, LegacyVersion, MetadataError, VersionId,
};

use super::values::{entries, list};
use crate::wire::cursor::Cursor;
use crate::wire::fields::Fields;

mod shared;

pub(crate) use shared::shared;

const KEYS: [&str; 8] = [
    "Version",
    "Format",
    "Stat",
    "Erasure",
    "Meta",
    "Parts",
    "VersionID",
    "DataDir",
];
const STAT: [&str; 2] = ["Size", "ModTime"];
const ERASURE: [&str; 7] = [
    "Algorithm",
    "DataBlocks",
    "ParityBlocks",
    "BlockSize",
    "Index",
    "Distribution",
    "Checksums",
];
const CHECKSUM: [&str; 3] = ["PartNumber", "Algorithm", "Hash"];
const PART: [&str; 6] = ["e", "n", "s", "as", "mt", "i"];
const VERSIONS: [&[u8]; 2] = [b"1.0.0", b"1.0.1"];
const FORMAT: &[u8] = b"xl";

fn corrupt() -> MetadataError {
    MetadataError::Corrupt("legacy object")
}

fn text(cursor: &mut Cursor<'_>) -> Result<Vec<u8>, MetadataError> {
    cursor.text().map(<[u8]>::to_vec)
}

fn blob(cursor: &mut Cursor<'_>) -> Result<Vec<u8>, MetadataError> {
    cursor.binary().map(<[u8]>::to_vec)
}

fn nanoseconds(cursor: &mut Cursor<'_>) -> Result<i64, MetadataError> {
    let (time, _) = msgp::read_time_bytes(cursor.rest()).map_err(|_| corrupt())?;
    time.0.timestamp_nanos_opt().ok_or_else(corrupt)
}

fn split(ns: i64) -> LegacyTime {
    LegacyTime {
        seconds: ns.div_euclid(1_000_000_000),
        nanos: ns.rem_euclid(1_000_000_000) as u32,
    }
}

fn time(cursor: &mut Cursor<'_>) -> Result<LegacyTime, MetadataError> {
    nanoseconds(cursor).map(split)
}

fn checksum(cursor: &mut Cursor<'_>) -> Result<LegacyChecksum, MetadataError> {
    let map = Fields::read(cursor.raw().unwrap_or_default(), &CHECKSUM)?;
    Ok(LegacyChecksum {
        part_number: map.read_or_zero(0, Cursor::int)?,
        algorithm: map.read_or_zero(1, Cursor::uint)?,
        hash: map.read_or_zero(2, blob)?,
    })
}

fn erasure(cursor: &mut Cursor<'_>) -> Result<LegacyErasure, MetadataError> {
    let map = Fields::read(cursor.raw().unwrap_or_default(), &ERASURE)?;
    Ok(LegacyErasure {
        algorithm: map.read_or_zero(0, text)?,
        data_shards: map.read_or_zero(1, Cursor::int)?,
        parity_shards: map.read_or_zero(2, Cursor::int)?,
        block_size: map.read_or_zero(3, Cursor::int)?,
        shard_index: map.read_or_zero(4, Cursor::int)?,
        distribution: map.read_or_zero(5, |cursor| list(cursor, Cursor::int))?,
        checksums: map.read_or_zero(6, |cursor| list(cursor, checksum))?,
    })
}

fn part(cursor: &mut Cursor<'_>) -> Result<LegacyPart, MetadataError> {
    let map = Fields::read(cursor.raw().unwrap_or_default(), &PART)?;
    Ok(LegacyPart {
        etag: map.read_or_zero(0, text)?,
        number: map.read_or_zero(1, Cursor::int)?,
        size: map.read_or_zero(2, Cursor::int)?,
        client_size: map.read_or_zero(3, Cursor::int)?,
        modified: map.read_or_zero(4, time)?,
        index: map.read_or_zero(5, blob)?,
    })
}

fn stat(cursor: &mut Cursor<'_>) -> Result<(i64, i64), MetadataError> {
    let map = Fields::read(cursor.raw().unwrap_or_default(), &STAT)?;
    Ok((map.read_or_zero(0, Cursor::int)?, map.read_or_zero(1, nanoseconds)?))
}

fn valid(object: &LegacyObject) -> Result<(), MetadataError> {
    let (data, parity) = (object.erasure.data_shards, object.erasure.parity_shards);
    let known = VERSIONS.contains(&object.format_version.as_slice()) && object.format == FORMAT;
    if known && data > 0 && data >= parity && parity >= 0 {
        Ok(())
    } else {
        Err(corrupt())
    }
}

pub(super) fn decode(section: &[u8], record: &[u8]) -> Result<LegacyVersion, MetadataError> {
    let map = Fields::read(section, &KEYS)?;
    let (size, modified_ns) = map.read_or_zero(2, stat)?;
    let object = LegacyObject {
        format_version: map.read_or_zero(0, text)?,
        format: map.read_or_zero(1, text)?,
        size,
        modified: split(modified_ns),
        erasure: map.read_or_zero(3, erasure)?,
        meta: map.read_or_zero(4, |cursor| entries(cursor, Cursor::text))?,
        parts: map.read_or_zero(5, |cursor| list(cursor, part))?,
        data_dir: map.read_or_zero(7, text)?,
    };
    valid(&object)?;
    Ok(LegacyVersion {
        id: VersionId::default(),
        modified_ns,
        object,
        body: record.to_vec(),
    })
}

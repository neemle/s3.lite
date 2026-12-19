use s3lite_stored_model::{
    LegacyChecksum, LegacyErasure, LegacyObject, LegacyPart, LegacyTime, LegacyVersion, MetadataError, VersionId,
};

use super::values::{entries, list};
use crate::wire::cursor::Cursor;
use crate::wire::fields::Fields;

mod shared;

pub(crate) use shared::shared;

pub(crate) const TIME_HEAD: [u8; 3] = [0xc7, 12, 5];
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

pub(crate) fn time_of(value: &[u8]) -> Option<LegacyTime> {
    let stored = value
        .strip_prefix(&TIME_HEAD)
        .and_then(|rest| rest.first_chunk::<12>())?;
    let mut wide = [0; 16];
    wide[4..].copy_from_slice(stored);
    let joined = u128::from_be_bytes(wide);
    Some(LegacyTime {
        seconds: (joined >> 32) as i64,
        nanos: joined as u32,
    })
}

fn time(cursor: &mut Cursor<'_>) -> Result<LegacyTime, MetadataError> {
    time_of(cursor.rest()).ok_or_else(corrupt)
}

fn nanoseconds(time: LegacyTime) -> i64 {
    time.seconds
        .saturating_mul(1_000_000_000)
        .saturating_add(i64::from(time.nanos))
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

fn stat(cursor: &mut Cursor<'_>) -> Result<(i64, LegacyTime), MetadataError> {
    let map = Fields::read(cursor.raw().unwrap_or_default(), &STAT)?;
    Ok((map.read_or_zero(0, Cursor::int)?, map.read_or_zero(1, time)?))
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
    let (size, modified) = map.read_or_zero(2, stat)?;
    let object = LegacyObject {
        format_version: map.read_or_zero(0, text)?,
        format: map.read_or_zero(1, text)?,
        size,
        modified,
        erasure: map.read_or_zero(3, erasure)?,
        meta: map.read_or_zero(4, |cursor| entries(cursor, Cursor::text))?,
        parts: map.read_or_zero(5, |cursor| list(cursor, part))?,
        data_dir: map.read_or_zero(7, text)?,
    };
    valid(&object)?;
    let modified_ns = nanoseconds(object.modified);
    Ok(LegacyVersion {
        id: VersionId::default(),
        modified_ns,
        object,
        body: record.to_vec(),
    })
}

/// The text of the `VersionID` of the section of a version of the first form.
pub(super) fn version_id(section: &[u8]) -> Option<Vec<u8>> {
    Fields::read(section, &KEYS).ok().and_then(|map| map.read_or_zero(6, text).ok())
}

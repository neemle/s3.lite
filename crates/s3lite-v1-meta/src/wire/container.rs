use s3lite_msgp as msgp;
use s3lite_stored_model::{Journal, MetadataError, VersionEntry};
use xxhash_rust::xxh64::xxh64;

use super::cursor::Cursor;
use super::header::{self, Header};
use super::inline;
use crate::body;

const MAGIC: &[u8] = b"XL2 ";
const FIRST_FORM: &[u8] = b"1   ";
const MAJOR: u16 = 1;
const MINOR: u16 = 3;
const METADATA_VERSION: u64 = 3;
const LONG_BINARY: u8 = 0xc6;
const CHECKSUM: u8 = 0xce;

fn age(found: u64, current: u64) -> Result<(), MetadataError> {
    match found.cmp(&current) {
        std::cmp::Ordering::Less => Err(MetadataError::OlderForm),
        std::cmp::Ordering::Equal => Ok(()),
        std::cmp::Ordering::Greater => Err(MetadataError::NewerForm),
    }
}

fn after_versions(record: &[u8]) -> Result<&[u8], MetadataError> {
    let rest = record.strip_prefix(MAGIC).ok_or(MetadataError::Unrecognized)?;
    let (versions, rest) = rest.split_first_chunk::<4>().ok_or(MetadataError::Unrecognized)?;
    if versions == FIRST_FORM {
        return Err(MetadataError::OlderForm);
    }
    age(u16::from_le_bytes([versions[0], versions[1]]).into(), MAJOR.into())?;
    age(u16::from_le_bytes([versions[2], versions[3]]).into(), MINOR.into())?;
    Ok(rest)
}

fn marked_number<'record>(
    rest: &'record [u8],
    marker: u8,
    what: &'static str,
) -> Result<(u32, &'record [u8]), MetadataError> {
    let (found, rest) = rest.split_first_chunk::<5>().ok_or(MetadataError::Corrupt(what))?;
    if found[0] != marker {
        return Err(MetadataError::Corrupt(what));
    }
    Ok((u32::from_be_bytes([found[1], found[2], found[3], found[4]]), rest))
}

fn checked_block(rest: &[u8]) -> Result<(&[u8], &[u8]), MetadataError> {
    let (length, rest) = marked_number(rest, LONG_BINARY, "length")?;
    let (block, rest) = rest
        .split_at_checked(length as usize)
        .ok_or(MetadataError::Corrupt("length"))?;
    let (expected, tail) = marked_number(rest, CHECKSUM, "checksum")?;
    if xxh64(block, 0) as u32 != expected {
        return Err(MetadataError::Corrupt("checksum"));
    }
    Ok((block, tail))
}

fn version_entry(cursor: &mut Cursor<'_>) -> Result<VersionEntry, MetadataError> {
    let header = Header::decode(cursor.binary()?)?;
    let (version, writer_stamp) = body::decode(cursor.binary()?, &header.id, header.modified_ns)?;
    header.matches(&version)?;
    let (fingerprint, flags, shards) = (header.fingerprint, header.flags, header.shards);
    Ok(VersionEntry { version, fingerprint, flags, shards, writer_stamp, carried: None })
}

fn versions(block: &[u8]) -> Result<Vec<VersionEntry>, MetadataError> {
    let mut cursor = Cursor::new(block);
    age(cursor.uint()?, METADATA_VERSION)?;
    age(cursor.uint()?, METADATA_VERSION)?;
    let count = usize::try_from(cursor.int()?).map_err(|_| MetadataError::Corrupt("version count"))?;
    if count > cursor.rest().len() {
        return Err(MetadataError::Corrupt("version count"));
    }
    let entries = (0..count)
        .map(|_| version_entry(&mut cursor))
        .collect::<Result<_, _>>()?;
    cursor.finish()?;
    Ok(entries)
}

pub(crate) fn decode(record: &[u8]) -> Result<Journal, MetadataError> {
    let (block, tail) = checked_block(after_versions(record)?)?;
    Ok(Journal {
        versions: versions(block)?,
        inline: inline::decode(tail)?,
        inline_tail: Vec::new(),
    })
}

fn block_of(entries: &[VersionEntry]) -> Vec<u8> {
    let block = msgp::append_uint64(msgp::append_uint64(Vec::new(), METADATA_VERSION), METADATA_VERSION);
    let block = msgp::append_int(block, entries.len() as i64);
    entries.iter().fold(block, |block, entry| {
        let block = msgp::append_bytes(block, &header::encode(entry));
        msgp::append_bytes(block, &body::encode(entry))
    })
}

pub(crate) fn encode(journal: &Journal) -> Vec<u8> {
    let block = block_of(&journal.versions);
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&MAJOR.to_le_bytes());
    out.extend_from_slice(&MINOR.to_le_bytes());
    out.push(LONG_BINARY);
    out.extend_from_slice(&(block.len() as u32).to_be_bytes());
    out.extend_from_slice(&block);
    out.push(CHECKSUM);
    out.extend_from_slice(&(xxh64(&block, 0) as u32).to_be_bytes());
    inline::append(out, &journal.inline)
}

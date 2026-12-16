//! A record of the current form as the server holds it: headers and bodies as they are stored, the section of inline
//! data as the server repairs it, and the errors of the server's loader.
mod header;
mod inline;
mod names;

use anyhow::anyhow;
use s3lite_msgp as msgp;
use s3lite_stored_model::{MetadataError, StoredRecord, StoredVersion};
use xxhash_rust::xxh64::xxh64;

use crate::rules::upgrade;

pub(crate) use names::of as names;

const MAGIC: &[u8] = b"XL2 ";
const MAJOR: u16 = 1;
const MINOR: u16 = 3;
const FORM: u8 = 3;
const LONG_BINARY: u8 = 0xc6;
const CHECKSUM: u8 = 0xce;
const OBJECT: u8 = 1;
const DELETE_MARKER: u8 = 2;

fn refused(error: impl std::fmt::Display) -> MetadataError {
    MetadataError::Refused(error.to_string())
}

/// The bytes behind the signature of a record that has an index of its versions.
fn indexed(record: &[u8]) -> Option<&[u8]> {
    let (versions, rest) = record.strip_prefix(MAGIC)?.split_first_chunk::<4>()?;
    let major = u16::from_le_bytes([versions[0], versions[1]]);
    let minor = u16::from_le_bytes([versions[2], versions[3]]);
    (major == MAJOR && minor >= MINOR && !rest.is_empty()).then_some(rest)
}

/// The metadata block, when its checksum holds, and what stands behind it.
fn block(rest: &[u8]) -> Result<(&[u8], &[u8]), MetadataError> {
    let (block, rest) = msgp::read_bytes_zc(rest).map_err(refused)?;
    let (expected, rest) = msgp::read_uint32_bytes(rest).map_err(refused)?;
    if xxh64(block, 0) as u32 != expected {
        return Err(MetadataError::Damaged);
    }
    Ok((block, rest))
}

/// The forms of the headers and of the bodies, the number of versions and the versions.
fn counted(block: &[u8]) -> Result<(u8, u8, usize, &[u8]), MetadataError> {
    let (headers, rest) = msgp::read_uint8_bytes(block).map_err(refused)?;
    let (bodies, rest) = msgp::read_uint8_bytes(rest).map_err(refused)?;
    if headers > FORM {
        return Err(refused(anyhow!("decodeXLHeaders: Unknown xl header version {headers}")));
    }
    if bodies > FORM {
        return Err(refused(anyhow!("decodeXLHeaders: Unknown xl meta version {bodies}")));
    }
    let (count, rest) = msgp::read_int_bytes(rest).map_err(refused)?;
    let Ok(count) = usize::try_from(count) else {
        return Err(refused(anyhow!("decodeXLHeaders: Negative version count {count}")));
    };
    if count > rest.len() / 4 {
        return Err(MetadataError::Damaged);
    }
    Ok((headers, bodies, count, rest))
}

/// Whether the server writes the version again while it loads it, or may do so.
fn rewritten(bodies: u8, kind: u8, body: &[u8]) -> bool {
    let index = bodies < FORM && kind == OBJECT && upgrade::marked(body);
    index || (bodies < 2 && kind == DELETE_MARKER)
}

fn versions(block: &[u8]) -> Result<Option<Vec<StoredVersion>>, MetadataError> {
    let (headers, bodies, count, mut rest) = counted(block)?;
    let mut found = Vec::with_capacity(count);
    for _ in 0..count {
        let (header, after_header) = msgp::read_bytes_zc(rest).map_err(refused)?;
        let (body, after) = msgp::read_bytes_zc(after_header).map_err(refused)?;
        rest = after;
        let header = header::decode(header, headers).map_err(refused)?;
        if rewritten(bodies, header.kind, body) {
            return Ok(None);
        }
        let body = body.to_vec();
        found.push(StoredVersion { header, body });
    }
    Ok(Some(found))
}

pub(crate) fn read(record: &[u8]) -> Result<Option<StoredRecord>, MetadataError> {
    let Some(rest) = indexed(record) else {
        return Ok(None);
    };
    let (block, section) = block(rest)?;
    let inline = inline::loaded(section);
    Ok(versions(block)?.map(|versions| StoredRecord { versions, inline }))
}

fn written(record: &StoredRecord, inline: &[u8]) -> Vec<u8> {
    let block = msgp::append_uint(msgp::append_uint(Vec::new(), FORM.into()), FORM.into());
    let block = msgp::append_int(block, record.versions.len() as i64);
    let block = record.versions.iter().fold(block, |block, version| {
        let block = msgp::append_bytes(block, &header::encode(&version.header));
        msgp::append_bytes(block, &version.body)
    });
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&MAJOR.to_le_bytes());
    out.extend_from_slice(&MINOR.to_le_bytes());
    out.push(LONG_BINARY);
    out.extend_from_slice(&(block.len() as u32).to_be_bytes());
    out.extend_from_slice(&block);
    out.push(CHECKSUM);
    out.extend_from_slice(&(xxh64(&block, 0) as u32).to_be_bytes());
    out.extend_from_slice(inline);
    out
}

pub(crate) fn without_unreferenced(record: &StoredRecord, names: &[String]) -> Option<Vec<u8>> {
    inline::without(&record.inline, names).map(|inline| written(record, &inline))
}

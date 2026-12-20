use crate::record::{BucketRecord, Document, STAMP_ORDER};
use s3lite_msgp as msgp;

/// The format the header of a file names.
pub const FORMAT: u16 = 1;
/// The version of the format the header of a file names.
pub const VERSION: u16 = 1;
/// The name of the file of a bucket.
pub const FILE_NAME: &str = ".metadata.bin";

const HEADER_LEN: usize = 4;
const FIXED_KEYS: u32 = 3;

/// Whether the keys of the bucket CORS configuration are written. A volume another server reads too gets a file without them
/// while no CORS configuration was ever kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CorsKeys {
    Written,
    Left,
}

/// Why a file is not a bucket record.
#[derive(Debug, thiserror::Error)]
pub enum RecordError {
    #[error("loadBucketMetadata: no data")]
    NoData,
    #[error("loadBucketMetadata: unknown format: {0}")]
    UnknownFormat(u16),
    #[error("loadBucketMetadata: unknown version: {0}")]
    UnknownVersion(u16),
    #[error(transparent)]
    Malformed(anyhow::Error),
}

/// The bytes of a file: the header and the document.
pub fn encode(record: &BucketRecord, cors: CorsKeys) -> Vec<u8> {
    let written = |document: &Document| cors == CorsKeys::Written || *document != Document::Cors;
    let documents = Document::ALL.into_iter().filter(written).collect::<Vec<_>>();
    let stamps = STAMP_ORDER.into_iter().filter(written).collect::<Vec<_>>();
    let mut out = Vec::new();
    out.extend_from_slice(&FORMAT.to_le_bytes());
    out.extend_from_slice(&VERSION.to_le_bytes());
    out = msgp::append_map_header(out, FIXED_KEYS + (documents.len() + stamps.len()) as u32);
    out = msgp::append_string(out, "Name");
    out = msgp::append_string(out, &record.name);
    out = msgp::append_string(out, "Created");
    out = msgp::append_wire_time(out, record.created);
    out = msgp::append_string(out, "LockEnabled");
    out = msgp::append_bool(out, record.legacy_lock);
    for document in documents {
        out = msgp::append_string(out, document.key());
        out = msgp::append_bytes(out, record.document(document));
    }
    for document in stamps {
        out = msgp::append_string(out, document.stamp_key());
        out = msgp::append_wire_time(out, record.stamp(document));
    }
    out
}

/// The record a file holds.
pub fn decode(data: &[u8]) -> Result<BucketRecord, RecordError> {
    decode_onto(BucketRecord::empty(), data)
}

/// The record a file holds, over `base`: what the file does not say stays as `base` has it. Nothing of a file that is damaged
/// in any place is taken.
pub fn decode_onto(base: BucketRecord, data: &[u8]) -> Result<BucketRecord, RecordError> {
    if data.len() <= HEADER_LEN {
        return Err(RecordError::NoData);
    }
    let format = u16::from_le_bytes([data[0], data[1]]);
    if format != FORMAT {
        return Err(RecordError::UnknownFormat(format));
    }
    let version = u16::from_le_bytes([data[2], data[3]]);
    if version != VERSION {
        return Err(RecordError::UnknownVersion(version));
    }
    msgp::decode_guard("BucketMetadata", || read_document(base, &data[HEADER_LEN..])).map_err(RecordError::Malformed)
}

fn read_document(mut record: BucketRecord, body: &[u8]) -> anyhow::Result<BucketRecord> {
    let (count, mut rest) = msgp::read_map_header_bytes(body)?;
    for _ in 0..count {
        let (key, after_key) = msgp::read_map_key_zc(rest)?;
        rest = read_field(&mut record, msgp::unsafe_string(key), after_key)?;
    }
    Ok(record)
}

fn read_field<'a>(record: &mut BucketRecord, key: &str, bytes: &'a [u8]) -> anyhow::Result<&'a [u8]> {
    if let Some(document) = Document::ALL.into_iter().find(|document| document.key() == key) {
        let (value, rest) = msgp::wrap(msgp::read_bytes_bytes(bytes), &[key])?;
        record.set_document(document, value);
        return Ok(rest);
    }
    if let Some(document) = STAMP_ORDER.into_iter().find(|document| document.stamp_key() == key) {
        let (value, rest) = msgp::wrap(msgp::read_wire_time_bytes(bytes), &[key])?;
        record.set_stamp(document, value);
        return Ok(rest);
    }
    match key {
        "Name" => {
            let (value, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &[key])?;
            record.name = value;
            Ok(rest)
        }
        "Created" => {
            let (value, rest) = msgp::wrap(msgp::read_wire_time_bytes(bytes), &[key])?;
            record.created = value;
            Ok(rest)
        }
        "LockEnabled" => {
            let (value, rest) = msgp::wrap(msgp::read_bool_bytes(bytes), &[key])?;
            record.legacy_lock = value;
            Ok(rest)
        }
        _ => msgp::skip(bytes),
    }
}

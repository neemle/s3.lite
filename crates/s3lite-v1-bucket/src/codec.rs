use crate::record::BucketRecord;

/// The format the header of a file names.
pub const FORMAT: u16 = 1;
/// The version of the format the header of a file names.
pub const VERSION: u16 = 1;
/// The name of the file of a bucket.
pub const FILE_NAME: &str = ".metadata.bin";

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
pub fn encode(_record: &BucketRecord, _cors: CorsKeys) -> Vec<u8> {
    Vec::new()
}

/// The record a file holds.
pub fn decode(data: &[u8]) -> Result<BucketRecord, RecordError> {
    decode_onto(BucketRecord::empty(), data)
}

/// The record a file holds, over `base`.
pub fn decode_onto(_base: BucketRecord, _data: &[u8]) -> Result<BucketRecord, RecordError> {
    Err(RecordError::NoData)
}

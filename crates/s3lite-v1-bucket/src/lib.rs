//! The bucket metadata record of the current on-disk format: a file of four header bytes (format and version, little
//! endian) followed by one MessagePack map that holds the name and creation time of a bucket, twelve configuration
//! documents and the time each of them was last changed.

mod codec;
mod record;

pub use codec::{CorsKeys, RecordError, FILE_NAME, FORMAT, VERSION, decode, decode_onto, encode};
pub use record::{BucketRecord, Document};

#[cfg(test)]
mod tests;

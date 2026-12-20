//! The heal progress record of a drive in the current on-disk format (`.healing.bin`): one MessagePack map of named
//! members, read in any order, unknown members passed over.

mod progress;

use s3lite_ports::ports::heal::HealRecords;
use s3lite_stored_model::{HealProgress, HealRecordError};

/// The heal records of the current on-disk form.
#[derive(Debug, Clone, Copy, Default)]
pub struct V1HealRecords;

impl HealRecords for V1HealRecords {
    fn encode_progress(&self, progress: &HealProgress) -> Vec<u8> {
        progress::encode(progress)
    }

    fn decode_progress(&self, record: &[u8], into: &mut HealProgress) -> Result<(), HealRecordError> {
        progress::decode(record, into)
    }
}

#[cfg(test)]
mod tests;

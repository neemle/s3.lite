//! The heal records of the original design, kept as the oracle: the encoder and the decoder of `HealingTracker`.

use s3lite_ports::cmd::HealingTracker;
use s3lite_ports::ports::heal::HealRecords;
use s3lite_stored_model::{HealProgress, HealRecordError};

pub struct OriginalRecords;

impl HealRecords for OriginalRecords {
    fn encode_progress(&self, progress: &HealProgress) -> Vec<u8> {
        let mut tracker = HealingTracker::default();
        tracker.restore_progress(progress.clone()).unwrap();
        tracker.encode_msg(Vec::new())
    }

    fn decode_progress(&self, record: &[u8], into: &mut HealProgress) -> Result<(), HealRecordError> {
        let mut tracker = HealingTracker::default();
        let verdict = tracker.unmarshal_msg(record).map(|_| ());
        *into = tracker.progress();
        verdict.map_err(|refused| HealRecordError::Unreadable(refused.to_string()))
    }
}

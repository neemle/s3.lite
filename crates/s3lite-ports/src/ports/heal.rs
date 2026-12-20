use s3lite_stored_model::{HealProgress, HealRecordError};

/// How the progress of healing a drive is kept on that drive.
pub trait HealRecords: Send + Sync {
    /// The bytes of the record of `progress`.
    fn encode_progress(&self, progress: &HealProgress) -> Vec<u8>;

    /// Reads a record into `into`, member by member. Whatever was read before the record turned out damaged stays in
    /// `into` next to the error: the caller decides whether that is usable, nothing is made up here.
    fn decode_progress(&self, record: &[u8], into: &mut HealProgress) -> Result<(), HealRecordError>;
}

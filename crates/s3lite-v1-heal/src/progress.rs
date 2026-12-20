use s3lite_stored_model::{HealProgress, HealRecordError};

pub(crate) fn encode(_progress: &HealProgress) -> Vec<u8> {
    Vec::new()
}

pub(crate) fn decode(_record: &[u8], _into: &mut HealProgress) -> Result<(), HealRecordError> {
    Err(HealRecordError::Unreadable("not written yet".to_string()))
}

//! Items lowered out of `cmd/erasure_object/part_03_pick_latest_quorum_files_info` so that the crates form a DAG (services split, phase A).



use s3lite_types::domain::types::ErasureError;
use crate::cmd::Error;
use s3lite_types::cmd::InsufficientReadQuorum;
use s3lite_types::cmd::RQ_INCONSISTENT_META;
use s3lite_kernel::domain::kernel::objnames::decode_dir_object;
pub fn listing_read_quorum_error(bucket: &str, object: &str) -> Error {
    InsufficientReadQuorum { bucket: bucket.to_string(), object: decode_dir_object(object), err: Some(anyhow::Error::new(ErasureError::ReadQuorum).into()), type_: RQ_INCONSISTENT_META }.into()
}

//! PORT OF go-src/cmd/batch-rotate.go (786 lines)

#![warn(unused_must_use)]

mod batch_key_rotation_type;
mod constants;
mod batch_job_key_rotate_encryption;
mod batch_rotate;
mod batch_key_rotate_filter;
mod batch_key_rotate_notification;
mod batch_job_key_rotate_flags;
mod batch_job_key_rotate_v1;
mod new_encryption;
mod rewrite_plan;
mod object_rewrite;
mod err_batch_rotate_moving_error;
mod batch_rotate_src_reader;
mod batch_rotate_shared_hash;
mod batch_rotate_tagged;
mod rotate_launch;
mod rotate_attempt;
mod rotate_run;
mod batch_key_rotation_job_error;

pub use batch_key_rotation_type::BatchKeyRotationType;
pub use constants::{SSEKMS, SSES3};
pub(crate) use constants::{
    BATCH_KEY_ROTATE_VERSION,
    BATCH_KEY_ROTATE_VERSION_V1, BATCH_KEY_ROTATION_FORMAT, BATCH_KEY_ROTATION_NAME,
};
pub use batch_job_key_rotate_encryption::BatchJobKeyRotateEncryption;
pub use batch_rotate::{batch_authoritative_version, batch_key_rotate_context, batch_rotate_read, keep_tags_and_expiry};
pub(crate) use batch_rotate::batch_authoritative_read;
pub use batch_key_rotate_filter::BatchKeyRotateFilter;
pub use batch_key_rotate_notification::BatchKeyRotateNotification;
pub use batch_job_key_rotate_flags::BatchJobKeyRotateFlags;
pub use batch_job_key_rotate_v1::BatchJobKeyRotateV1;
pub use new_encryption::NewEncryption;
pub use rewrite_plan::RewritePlan;
pub use object_rewrite::ObjectRewrite;
pub use err_batch_rotate_moving_error::ErrBatchRotateMovingError;
pub use batch_key_rotation_job_error::BatchKeyRotationJobError;
pub use crate::batch_job_info::*;


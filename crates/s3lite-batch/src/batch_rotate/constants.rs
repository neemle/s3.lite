use std::borrow::Cow;
use crate::batch_rotate::batch_key_rotation_type::BatchKeyRotationType;
use crate::batch_rotate::err_batch_rotate_moving_error::ErrBatchRotateMovingError;

pub const SSES3: BatchKeyRotationType = BatchKeyRotationType(Cow::Borrowed("sse-s3"));

pub const SSEKMS: BatchKeyRotationType = BatchKeyRotationType(Cow::Borrowed("sse-kms"));

pub(crate) static ERR_BATCH_ROTATE_MOVING: ErrBatchRotateMovingError = ErrBatchRotateMovingError;

pub(crate) const BATCH_KEY_ROTATION_NAME: &str = "batch-rotate.bin";

pub(crate) const BATCH_KEY_ROTATION_FORMAT: u16 = 1;

pub(crate) const BATCH_KEY_ROTATE_VERSION_V1: u16 = 1;

pub(crate) const BATCH_KEY_ROTATE_VERSION: u16 = BATCH_KEY_ROTATE_VERSION_V1;

pub(crate) const BATCH_KEY_ROTATE_API_VERSION: &str = "v1";

pub(crate) const BATCH_KEY_ROTATE_JOB_DEFAULT_RETRIES: i64 = 3;

pub(crate) const BATCH_KEY_ROTATE_JOB_DEFAULT_RETRY_DELAY: i64 = 25 * 1_000_000;


// Supported set sizes this is used to find the optimal
// single set size.
pub(crate) static SET_SIZES: [u64; 15] = [2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];

// Override set drive count for manual distribution.
pub const ENV_ERASURE_SET_DRIVE_COUNT: &str = "S3LITE_ERASURE_SET_DRIVE_COUNT";

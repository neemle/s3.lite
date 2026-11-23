use s3lite_api::cmd::*;
use s3lite_types::cmd::*;

// ---- legacy usage caches ----

pub(super) const NEW_LEN: usize = 11;

// dataUsageBucketLen
pub(super) const V1_LEN: usize = 7;

// ---- xl.meta header format 3, meta format 3 ----

pub(super) const VID: [u8; 16] = [0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f, 0x20];

pub(super) const MOD_NS: i64 = 1_700_000_000_123_456_789;

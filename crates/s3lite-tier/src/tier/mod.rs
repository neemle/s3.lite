//! PORT OF go-src/cmd/tier.go (594 lines)

#![warn(unused_must_use)]

#[cfg(test)]
mod tests;

mod constants;

pub use constants::{TIER_CFG_REFRESH_AT_HDR, TIER_CLIENT_PREFIX};
pub use s3lite_types::reloc::usage::ERR_TIER_BACKEND_IN_USE;
pub use s3lite_types::reloc::usage::ERR_TIER_BACKEND_NOT_EMPTY;
pub use s3lite_types::reloc::usage::ERR_TIER_INVALID_CONFIG;
pub use s3lite_types::reloc::usage::ERR_TIER_MISSING_CREDENTIALS;
pub use s3lite_types::reloc::usage::ERR_TIER_TYPE_UNSUPPORTED;

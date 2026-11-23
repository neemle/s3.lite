use base64::Engine as _;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};

// Failures of a tier configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum TierConfigError {
    /// Error returned by tier configuration validation.
    #[error("Tier name can't be empty")]
    NameEmpty,
    #[error("Invalid tier config")]
    InvalidConfig,
    #[error("Invalid tier config version")]
    InvalidConfigVersion,
    #[error("Unsupported tier type")]
    TypeUnsupported,
}

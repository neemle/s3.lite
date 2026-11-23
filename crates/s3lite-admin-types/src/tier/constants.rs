use base64::Engine as _;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use crate::tier::tier_type::TierType;

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// TierConfigVer refers to the current tier config version
pub const TIER_CONFIG_VER: &str = "v1";

/// Unsupported refers to remote tier backend that is not supported in this version
pub const UNSUPPORTED: TierType = TierType(0);

/// S3 refers to AWS S3 compatible backend
pub const S3: TierType = TierType(1);

/// Azure refers to Azure Blob Storage
pub const AZURE: TierType = TierType(2);

/// GCS refers to Google Cloud Storage
pub const GCS: TierType = TierType(3);

/// s3.lite refers to s3.lite object storage backend
pub const SRV: TierType = TierType(4);

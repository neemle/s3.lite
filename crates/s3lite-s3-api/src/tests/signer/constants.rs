use s3lite_time::Timestamp;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

pub const SIGN_V4_ALGORITHM: &str = "AWS4-HMAC-SHA256";

pub(crate) const ISO8601_DATE_FORMAT: &str = "%Y%m%dT%H%M%SZ";

pub(crate) const YYYYMMDD: &str = "%Y%m%d";

pub(crate) const UNSIGNED_PAYLOAD: &str = "UNSIGNED-PAYLOAD";

pub(crate) const STREAMING_SIGN_ALGORITHM: &str = "STREAMING-AWS4-HMAC-SHA256-PAYLOAD";

pub(crate) const STREAMING_PAYLOAD_HDR: &str = "AWS4-HMAC-SHA256-PAYLOAD";

pub const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

// ---------------------------------------------------------------------------------------------
// Signature V2

pub(super) const SIGN_V2_ALGORITHM: &str = "AWS";

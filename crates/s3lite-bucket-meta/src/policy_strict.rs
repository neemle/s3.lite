//! PORT OF go-src/cmd/policy-strict.go (159 lines)
#![warn(unused_must_use)]
use s3lite_service_core::cmd::Result;
use s3lite_service_core::cmd::validate_strict_iam_policy_wire;
use serde_json::value::RawValue;
use s3lite_policy::domain::policy;

/// The largest bucket policy document (AWS: 20 KiB).
pub const MAX_BUCKET_POLICY_SIZE: i64 = 20 * s3lite_kernel::domain::kernel::units::KIB;

/// The largest CORS configuration document.
pub const MAX_BUCKET_CORS_SIZE: i64 = 64 * s3lite_kernel::domain::kernel::units::KIB;









pub fn parse_policy_strict_bytes(data: &[u8]) -> Result<policy::Policy> {
    let trimmed = validate_strict_iam_policy_wire(data)?;
    let p = policy::parse_config_strict(&mut std::io::Cursor::new(trimmed))?;
    if p.is_blank() {
        return Err(policy::errorf("empty policies are not allowed"));
    }
    Ok(p)
}

pub fn parse_session_policy_strict_bytes(data: &[u8]) -> Result<policy::Policy> {
    let trimmed = validate_strict_iam_policy_wire(data)?;
    policy::parse_config_strict(&mut std::io::Cursor::new(trimmed))
}




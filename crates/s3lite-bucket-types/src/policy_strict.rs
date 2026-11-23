//! Items lowered out of `cmd/policy_strict` so that the crates form a DAG (services split, phase A).

use serde::Deserialize;
use anyhow::Result;
use serde::Serialize;
use serde_json::value::RawValue;
use s3lite_policy::domain::policy;

// json.RawMessage
pub type RawMessage = Option<Box<RawValue>>;

// TODO(port): `omitempty` on json.RawMessage fields is expressed via skip_serializing_if + default.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(rename = "strictIAMStatementWire")]
pub struct StrictIAMStatementWire {
    #[serde(rename = "Sid", default, skip_serializing_if = "policy::ID::is_empty")]
    pub sid: policy::ID,
    #[serde(rename = "Effect", default)]
    pub effect: policy::Effect,
    #[serde(rename = "Action", default, skip_serializing_if = "Option::is_none")]
    pub actions: RawMessage,
    #[serde(rename = "NotAction", default, skip_serializing_if = "Option::is_none")]
    pub not_actions: RawMessage,
    #[serde(rename = "Resource", default, skip_serializing_if = "Option::is_none")]
    pub resources: RawMessage,
    #[serde(rename = "NotResource", default, skip_serializing_if = "Option::is_none")]
    pub not_resources: RawMessage,
    #[serde(rename = "Condition", default, skip_serializing_if = "Option::is_none")]
    pub conditions: RawMessage,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(rename = "strictIAMPolicyWire")]
pub struct StrictIAMPolicyWire {
    #[serde(rename = "ID", default, skip_serializing_if = "policy::ID::is_empty")]
    pub id: policy::ID,
    #[serde(rename = "Version", default)]
    pub version: String,
    #[serde(rename = "Statement", default)]
    pub statements: Vec<StrictIAMStatementWire>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(rename = "strictPrincipalWire")]
pub struct StrictPrincipalWire {
    #[serde(rename = "AWS")]
    pub aws: Box<RawValue>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(rename = "strictBucketStatementWire")]
pub struct StrictBucketStatementWire {
    #[serde(rename = "Sid", default, skip_serializing_if = "policy::ID::is_empty")]
    pub sid: policy::ID,
    #[serde(rename = "Effect", default)]
    pub effect: policy::Effect,
    #[serde(rename = "Principal", default, skip_serializing_if = "Option::is_none")]
    pub principal: RawMessage,
    #[serde(rename = "Action", default, skip_serializing_if = "Option::is_none")]
    pub actions: RawMessage,
    #[serde(rename = "NotAction", default, skip_serializing_if = "Option::is_none")]
    pub not_actions: RawMessage,
    #[serde(rename = "Resource", default, skip_serializing_if = "Option::is_none")]
    pub resources: RawMessage,
    #[serde(rename = "NotResource", default, skip_serializing_if = "Option::is_none")]
    pub not_resources: RawMessage,
    #[serde(rename = "Condition", default, skip_serializing_if = "Option::is_none")]
    pub conditions: RawMessage,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(rename = "strictBucketPolicyWire")]
pub struct StrictBucketPolicyWire {
    #[serde(rename = "ID", default, skip_serializing_if = "policy::ID::is_empty")]
    pub id: policy::ID,
    #[serde(rename = "Version", default)]
    pub version: String,
    #[serde(rename = "Statement", default)]
    pub statements: Vec<StrictBucketStatementWire>,
}

// bytes.TrimSpace
pub fn bytes_trim_space(bytes: &[u8]) -> &[u8] {
    let mut s = 0;
    let mut e = bytes.len();
    while s < e && (bytes[s] as char).is_ascii_whitespace() {
        s += 1;
    }
    while e > s && (bytes[e - 1] as char).is_ascii_whitespace() {
        e -= 1;
    }
    &bytes[s..e]
}

pub fn validate_strict_iam_policy_wire(data: &[u8]) -> Result<Vec<u8>> {
    let trimmed = bytes_trim_space(data);
    if trimmed.is_empty() || trimmed[0] != b'{' {
        return Err(policy::errorf("policy must be a JSON object"));
    }
    // dec.DisallowUnknownFields() is expressed with #[serde(deny_unknown_fields)]
    let mut dec = serde_json::Deserializer::from_slice(trimmed);
    let _wire: StrictIAMPolicyWire = match <StrictIAMPolicyWire as Deserialize>::deserialize(&mut dec) {
        Err(error) => return Err(policy::errorf(&error.to_string())),
        Ok(w) => w,
    };
    match <serde_json::Value as Deserialize>::deserialize(&mut dec) {
        Err(error) if error.is_eof() => {}
        Ok(_) => return Err(policy::errorf("unexpected trailing JSON data in policy")),
        Err(error) => return Err(policy::errorf(&error.to_string())),
    }
    Ok(trimmed.to_vec())
}

// Snapshot imports retain supported historical policy semantics while rejecting
// unknown JSON fields that could silently discard restrictions.
pub fn parse_policy_snapshot_bytes(data: &[u8]) -> Result<policy::Policy> {
    let trimmed = validate_strict_iam_policy_wire(data)?;
    policy::parse_config(&mut std::io::Cursor::new(trimmed))
}

pub fn validate_strict_principal_wire(raw: &RawMessage) -> Result<()> {
    let raw_str: &str = raw.as_ref().map_or("", |r| r.get());
    let trimmed = bytes_trim_space(raw_str.as_bytes());
    if trimmed.is_empty() || trimmed[0] != b'{' {
        return Ok(());
    }
    let mut dec = serde_json::Deserializer::from_slice(trimmed);
    let pw: StrictPrincipalWire = match <StrictPrincipalWire as Deserialize>::deserialize(&mut dec) {
        Err(error) => return Err(policy::errorf(&error.to_string())),
        Ok(w) => w,
    };
    match <serde_json::Value as Deserialize>::deserialize(&mut dec) {
        Err(error) if error.is_eof() => {}
        Ok(_) => return Err(policy::errorf("unexpected trailing JSON data in principal")),
        Err(error) => return Err(policy::errorf(&error.to_string())),
    }
    if bytes_trim_space(pw.aws.get().as_bytes()).is_empty() {
        return Err(policy::errorf(&format!("invalid principal '{raw_str}'")));
    }
    Ok(())
}

pub fn parse_bucket_policy_strict_bytes(data: &[u8], bucket: &str) -> Result<policy::BucketPolicy> {
    let trimmed = bytes_trim_space(data);
    if trimmed.is_empty() || trimmed[0] != b'{' {
        return Err(policy::errorf("bucket policy must be a JSON object"));
    }
    let mut dec = serde_json::Deserializer::from_slice(trimmed);
    let wire: StrictBucketPolicyWire = match <StrictBucketPolicyWire as Deserialize>::deserialize(&mut dec) {
        Err(error) => return Err(policy::errorf(&error.to_string())),
        Ok(w) => w,
    };
    match <serde_json::Value as Deserialize>::deserialize(&mut dec) {
        Err(error) if error.is_eof() => {}
        Ok(_) => return Err(policy::errorf("unexpected trailing JSON data in bucket policy")),
        Err(error) => return Err(policy::errorf(&error.to_string())),
    }
    for state in wire.statements.iter() {
        validate_strict_principal_wire(&state.principal)?;
    }
    policy::parse_bucket_policy_config(&mut std::io::Cursor::new(trimmed), bucket)
}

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

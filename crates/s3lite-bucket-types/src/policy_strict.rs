//! Items lowered out of `cmd/policy_strict` so that the crates form a DAG (services split, phase A).

use serde::Deserialize;
use anyhow::Result;
use serde::Serialize;
use s3lite_kernel::domain::kernel::json_text::JsonText;
use s3lite_policy::domain::policy;
use s3lite_types::reloc::iam::whole_built_in;

// json.RawMessage
pub type RawMessage = Option<Box<JsonText>>;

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
    // `null` is a policy without statements, as the original server writes one.
    #[serde(rename = "Statement", default, deserialize_with = "null_as_empty")]
    pub statements: Vec<StrictIAMStatementWire>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(rename = "strictPrincipalWire")]
pub struct StrictPrincipalWire {
    #[serde(rename = "AWS")]
    pub aws: Box<JsonText>,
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

fn null_as_empty<'de, D, T>(deserializer: D) -> std::result::Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::deserialize(deserializer).map(Option::unwrap_or_default)
}

// bytes.TrimSpace
pub fn bytes_trim_space(bytes: &[u8]) -> &[u8] {
    bytes.trim_ascii()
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

/// The policy `name` as a peer or an export hands it over. Whoever takes a named policy from outside parses it here: the
/// form of a built-in that the original server can read is that built-in.
pub fn parse_named_policy(name: &str, data: &[u8]) -> Result<policy::Policy> {
    parse_policy_snapshot_bytes(data).map(|received| whole_built_in(name, received))
}

pub fn validate_strict_principal_wire(raw: &RawMessage) -> Result<()> {
    let raw_str: &str = raw.as_ref().map_or("", |r| r.get());
    let trimmed = bytes_trim_space(raw_str.as_bytes());
    if trimmed.is_empty() || trimmed[0] != b'{' {
        return Ok(());
    }
    // A raw message holds exactly one JSON value, so there is no data behind it to refuse: the parse takes the whole text.
    serde_json::from_slice::<StrictPrincipalWire>(trimmed).map(|_wire| ()).map_err(|error| policy::errorf(&error.to_string()))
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

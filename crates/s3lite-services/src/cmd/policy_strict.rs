//! PORT OF go-src/cmd/policy-strict.go (159 lines)
#![warn(unused_must_use)]
use crate::prelude::*;
use serde_json::value::RawValue;
use crate::pkg::policy;

/// The largest bucket policy document (AWS: 20 KiB).
pub const maxBucketPolicySize: i64 = 20 * crate::domain::kernel::units::KIB;

/// The largest CORS configuration document.
pub const maxBucketCorsSize: i64 = 64 * crate::domain::kernel::units::KIB;

// json.RawMessage
pub type RawMessage = Option<Box<RawValue>>;

// TODO(port): `omitempty` on json.RawMessage fields is expressed via skip_serializing_if + default.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct strictIAMStatementWire {
    #[serde(rename = "Sid", default, skip_serializing_if = "policy::ID::is_empty")]
    pub SID: policy::ID,
    #[serde(rename = "Effect", default)]
    pub Effect: policy::Effect,
    #[serde(rename = "Action", default, skip_serializing_if = "Option::is_none")]
    pub Actions: RawMessage,
    #[serde(rename = "NotAction", default, skip_serializing_if = "Option::is_none")]
    pub NotActions: RawMessage,
    #[serde(rename = "Resource", default, skip_serializing_if = "Option::is_none")]
    pub Resources: RawMessage,
    #[serde(rename = "NotResource", default, skip_serializing_if = "Option::is_none")]
    pub NotResources: RawMessage,
    #[serde(rename = "Condition", default, skip_serializing_if = "Option::is_none")]
    pub Conditions: RawMessage,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct strictIAMPolicyWire {
    #[serde(rename = "ID", default, skip_serializing_if = "policy::ID::is_empty")]
    pub ID: policy::ID,
    #[serde(rename = "Version", default)]
    pub Version: String,
    #[serde(rename = "Statement", default)]
    pub Statements: Vec<strictIAMStatementWire>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct strictPrincipalWire {
    #[serde(rename = "AWS")]
    pub AWS: Box<RawValue>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct strictBucketStatementWire {
    #[serde(rename = "Sid", default, skip_serializing_if = "policy::ID::is_empty")]
    pub SID: policy::ID,
    #[serde(rename = "Effect", default)]
    pub Effect: policy::Effect,
    #[serde(rename = "Principal", default, skip_serializing_if = "Option::is_none")]
    pub Principal: RawMessage,
    #[serde(rename = "Action", default, skip_serializing_if = "Option::is_none")]
    pub Actions: RawMessage,
    #[serde(rename = "NotAction", default, skip_serializing_if = "Option::is_none")]
    pub NotActions: RawMessage,
    #[serde(rename = "Resource", default, skip_serializing_if = "Option::is_none")]
    pub Resources: RawMessage,
    #[serde(rename = "NotResource", default, skip_serializing_if = "Option::is_none")]
    pub NotResources: RawMessage,
    #[serde(rename = "Condition", default, skip_serializing_if = "Option::is_none")]
    pub Conditions: RawMessage,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct strictBucketPolicyWire {
    #[serde(rename = "ID", default, skip_serializing_if = "policy::ID::is_empty")]
    pub ID: policy::ID,
    #[serde(rename = "Version", default)]
    pub Version: String,
    #[serde(rename = "Statement", default)]
    pub Statements: Vec<strictBucketStatementWire>,
}

// bytes.TrimSpace
fn bytesTrimSpace(b: &[u8]) -> &[u8] {
    let mut s = 0;
    let mut e = b.len();
    while s < e && (b[s] as char).is_ascii_whitespace() {
        s += 1;
    }
    while e > s && (b[e - 1] as char).is_ascii_whitespace() {
        e -= 1;
    }
    &b[s..e]
}

pub(crate) fn validateStrictIAMPolicyWire(data: &[u8]) -> Result<Vec<u8>> {
    let trimmed = bytesTrimSpace(data);
    if trimmed.is_empty() || trimmed[0] != b'{' {
        return Err(policy::Errorf("policy must be a JSON object"));
    }
    // dec.DisallowUnknownFields() is expressed with #[serde(deny_unknown_fields)]
    let mut dec = serde_json::Deserializer::from_slice(trimmed);
    let _wire: strictIAMPolicyWire = match <strictIAMPolicyWire as Deserialize>::deserialize(&mut dec) {
        Err(err) => return Err(policy::Errorf(&err.to_string())),
        Ok(w) => w,
    };
    match <serde_json::Value as Deserialize>::deserialize(&mut dec) {
        Err(err) if err.is_eof() => {}
        Ok(_) => return Err(policy::Errorf("unexpected trailing JSON data in policy")),
        Err(err) => return Err(policy::Errorf(&err.to_string())),
    }
    Ok(trimmed.to_vec())
}

pub fn parsePolicyStrictBytes(data: &[u8]) -> Result<policy::Policy> {
    let trimmed = validateStrictIAMPolicyWire(data)?;
    let p = policy::ParseConfigStrict(&mut std::io::Cursor::new(trimmed))?;
    if p.IsEmpty() {
        return Err(policy::Errorf("empty policies are not allowed"));
    }
    Ok(p)
}

pub fn parseSessionPolicyStrictBytes(data: &[u8]) -> Result<policy::Policy> {
    let trimmed = validateStrictIAMPolicyWire(data)?;
    policy::ParseConfigStrict(&mut std::io::Cursor::new(trimmed))
}

// Snapshot imports retain supported historical policy semantics while rejecting
// unknown JSON fields that could silently discard restrictions.
pub fn parsePolicySnapshotBytes(data: &[u8]) -> Result<policy::Policy> {
    let trimmed = validateStrictIAMPolicyWire(data)?;
    policy::ParseConfig(&mut std::io::Cursor::new(trimmed))
}

pub(crate) fn validateStrictPrincipalWire(raw: &RawMessage) -> Result<()> {
    let rawStr: &str = raw.as_ref().map_or("", |r| r.get());
    let trimmed = bytesTrimSpace(rawStr.as_bytes());
    if trimmed.is_empty() || trimmed[0] != b'{' {
        return Ok(());
    }
    let mut dec = serde_json::Deserializer::from_slice(trimmed);
    let pw: strictPrincipalWire = match <strictPrincipalWire as Deserialize>::deserialize(&mut dec) {
        Err(err) => return Err(policy::Errorf(&err.to_string())),
        Ok(w) => w,
    };
    match <serde_json::Value as Deserialize>::deserialize(&mut dec) {
        Err(err) if err.is_eof() => {}
        Ok(_) => return Err(policy::Errorf("unexpected trailing JSON data in principal")),
        Err(err) => return Err(policy::Errorf(&err.to_string())),
    }
    if bytesTrimSpace(pw.AWS.get().as_bytes()).is_empty() {
        return Err(policy::Errorf(&format!("invalid principal '{rawStr}'")));
    }
    Ok(())
}

pub fn parseBucketPolicyStrictBytes(data: &[u8], bucket: &str) -> Result<policy::BucketPolicy> {
    let trimmed = bytesTrimSpace(data);
    if trimmed.is_empty() || trimmed[0] != b'{' {
        return Err(policy::Errorf("bucket policy must be a JSON object"));
    }
    let mut dec = serde_json::Deserializer::from_slice(trimmed);
    let wire: strictBucketPolicyWire = match <strictBucketPolicyWire as Deserialize>::deserialize(&mut dec) {
        Err(err) => return Err(policy::Errorf(&err.to_string())),
        Ok(w) => w,
    };
    match <serde_json::Value as Deserialize>::deserialize(&mut dec) {
        Err(err) if err.is_eof() => {}
        Ok(_) => return Err(policy::Errorf("unexpected trailing JSON data in bucket policy")),
        Err(err) => return Err(policy::Errorf(&err.to_string())),
    }
    for st in wire.Statements.iter() {
        validateStrictPrincipalWire(&st.Principal)?;
    }
    policy::ParseBucketPolicyConfig(&mut std::io::Cursor::new(trimmed), bucket)
}

//! github.com/minio/minio-go/v7/pkg/policy -- legacy bucket access policy data structures.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use super::set::{self, StringSet};
use std::borrow::Cow;

// BucketPolicy - Bucket level policy.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BucketPolicy(pub Cow<'static, str>);

impl Default for BucketPolicy {
    fn default() -> Self {
        BucketPolicy(Cow::Borrowed(""))
    }
}

// Different types of Policies currently supported for buckets.
pub const BucketPolicyNone: BucketPolicy = BucketPolicy(Cow::Borrowed("none"));
pub const BucketPolicyReadOnly: BucketPolicy = BucketPolicy(Cow::Borrowed("readonly"));
pub const BucketPolicyReadWrite: BucketPolicy = BucketPolicy(Cow::Borrowed("readwrite"));
pub const BucketPolicyWriteOnly: BucketPolicy = BucketPolicy(Cow::Borrowed("writeonly"));

impl BucketPolicy {
    // IsValidBucketPolicy - returns true if policy is valid and supported, false otherwise.
    pub fn IsValidBucketPolicy(&self) -> bool {
        matches!(self.0.as_ref(), "none" | "readonly" | "readwrite" | "writeonly")
    }

    pub fn String(&self) -> String {
        self.0.to_string()
    }
}

impl std::fmt::Display for BucketPolicy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl From<&str> for BucketPolicy {
    fn from(s: &str) -> Self {
        BucketPolicy(Cow::Owned(s.to_string()))
    }
}
impl From<String> for BucketPolicy {
    fn from(s: String) -> Self {
        BucketPolicy(Cow::Owned(s))
    }
}

// User - canonical users list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct User {
    pub AWS: StringSet,
    pub CanonicalUser: StringSet,
}

impl Serialize for User {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut n = 0;
        if !self.AWS.IsEmpty() {
            n += 1;
        }
        if !self.CanonicalUser.IsEmpty() {
            n += 1;
        }
        let mut m = serializer.serialize_map(Some(n))?;
        if !self.AWS.IsEmpty() {
            m.serialize_entry("AWS", &self.AWS)?;
        }
        if !self.CanonicalUser.IsEmpty() {
            m.serialize_entry("CanonicalUser", &self.CanonicalUser)?;
        }
        m.end()
    }
}

impl<'de> Deserialize<'de> for User {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(deserializer)?;
        match v {
            serde_json::Value::String(s) => {
                // Principal: "*"
                Ok(User { AWS: set::CreateStringSet(vec![s]), CanonicalUser: StringSet::default() })
            }
            serde_json::Value::Object(m) => {
                let mut u = User::default();
                if let Some(a) = m.get("AWS") {
                    u.AWS = serde_json::from_value(a.clone()).map_err(serde::de::Error::custom)?;
                }
                if let Some(c) = m.get("CanonicalUser") {
                    u.CanonicalUser = serde_json::from_value(c.clone()).map_err(serde::de::Error::custom)?;
                }
                Ok(u)
            }
            serde_json::Value::Null => Ok(User::default()),
            other => Err(serde::de::Error::custom(format!("invalid principal {}", other))),
        }
    }
}

// ConditionKeyMap - map of condition key and the set of its values.
pub type ConditionKeyMap = HashMap<String, StringSet>;

// ConditionMap - map of condition and its key map.
pub type ConditionMap = HashMap<String, ConditionKeyMap>;

// Statement - minio policy statement
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Statement {
    #[serde(rename = "Action", default)]
    pub Actions: StringSet,
    #[serde(rename = "Condition", default, skip_serializing_if = "HashMap::is_empty")]
    pub Conditions: ConditionMap,
    #[serde(rename = "Effect", default)]
    pub Effect: String,
    #[serde(rename = "Principal", default)]
    pub Principal: User,
    #[serde(rename = "Resource", default)]
    pub Resources: StringSet,
    #[serde(rename = "Sid", default)]
    pub Sid: String,
}

// BucketAccessPolicy - collection of canned bucket policy statements.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BucketAccessPolicy {
    #[serde(rename = "Version", default)]
    pub Version: String,
    #[serde(rename = "Statement", default)]
    pub Statements: Vec<Statement>,
}

// Error is the error type for this module (Go: various errors.New values).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}
impl std::error::Error for Error {}

// TODO(port): GetPolicy / SetPolicy / GetPolicies / ListPolicies helpers of minio-go/pkg/policy are not
// ported; only the data model is used by call sites.

//! s3client/pkg/policy -- legacy bucket access policy data structures.
#![warn(unused_must_use)]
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


impl BucketPolicy {

    pub fn string(&self) -> String {
        self.0.to_string()
    }
}

impl std::fmt::Display for BucketPolicy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl From<&str> for BucketPolicy {
    fn from(text: &str) -> Self {
        BucketPolicy(Cow::Owned(text.to_string()))
    }
}
impl From<String> for BucketPolicy {
    fn from(text: String) -> Self {
        BucketPolicy(Cow::Owned(text))
    }
}

// User - canonical users list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct User {
    pub aws: StringSet,
    pub canonical_user: StringSet,
}

impl Serialize for User {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut n = 0;
        if !self.aws.is_blank() {
            n += 1;
        }
        if !self.canonical_user.is_blank() {
            n += 1;
        }
        let mut m = serializer.serialize_map(Some(n))?;
        if !self.aws.is_blank() {
            m.serialize_entry("AWS", &self.aws)?;
        }
        if !self.canonical_user.is_blank() {
            m.serialize_entry("CanonicalUser", &self.canonical_user)?;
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
                Ok(User { aws: set::create_string_set(vec![s]), canonical_user: StringSet::default() })
            }
            serde_json::Value::Object(m) => {
                let mut u = User::default();
                if let Some(a) = m.get("AWS") {
                    u.aws = serde_json::from_value(a.clone()).map_err(serde::de::Error::custom)?;
                }
                if let Some(c) = m.get("CanonicalUser") {
                    u.canonical_user = serde_json::from_value(c.clone()).map_err(serde::de::Error::custom)?;
                }
                Ok(u)
            }
            serde_json::Value::Null => Ok(User::default()),
            other => Err(serde::de::Error::custom(format!("invalid principal {other}"))),
        }
    }
}

// ConditionKeyMap - map of condition key and the set of its values.
pub(crate) type ConditionKeyMap = HashMap<String, StringSet>;

// ConditionMap - map of condition and its key map.
pub(crate) type ConditionMap = HashMap<String, ConditionKeyMap>;

// Statement - s3.lite policy statement
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Statement {
    #[serde(rename = "Action", default)]
    pub actions: StringSet,
    #[serde(rename = "Condition", default, skip_serializing_if = "HashMap::is_empty")]
    pub conditions: ConditionMap,
    #[serde(rename = "Effect", default)]
    pub effect: String,
    #[serde(rename = "Principal", default)]
    pub principal: User,
    #[serde(rename = "Resource", default)]
    pub resources: StringSet,
    #[serde(rename = "Sid", default)]
    pub sid: String,
}

// BucketAccessPolicy - collection of canned bucket policy statements.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BucketAccessPolicy {
    #[serde(rename = "Version", default)]
    pub version: String,
    #[serde(rename = "Statement", default)]
    pub statements: Vec<Statement>,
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

// TODO(port): GetPolicy / SetPolicy / GetPolicies / ListPolicies helpers of S3 client/pkg/policy are not
// ported; only the data model is used by call sites.

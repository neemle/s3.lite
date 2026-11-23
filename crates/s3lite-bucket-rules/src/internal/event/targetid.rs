//! PORT OF go-src/internal/event/targetid.go (74 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::internal::event::arn::ARN;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;

// TargetID - holds identification and name strings of notification target.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TargetID {
    pub id: String,
    pub name: String,
}

impl std::fmt::Display for TargetID {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}

// TargetID is encoded as its string form in JSON (MarshalJSON/UnmarshalJSON).
impl Serialize for TargetID {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.string())
    }
}

impl<'de> Deserialize<'de> for TargetID {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        parse_target_id(&text).map_err(serde::de::Error::custom)
    }
}

impl TargetID {
    // String - returns string representation.
    pub fn string(&self) -> String {
        self.id.clone() + ":" + &self.name
    }

    // ToARN - converts to ARN.
    pub fn to_arn(&self, region: &str) -> ARN {
        ARN { target_id: self.clone(), region: region.to_string() }
    }
}

// parseTargetID - parses string to TargetID.
pub fn parse_target_id(text: &str) -> Result<TargetID> {
    let tokens: Vec<&str> = text.split(':').collect();
    if tokens.len() != 2 {
        return Err(anyhow!("invalid TargetID format '{}'", text));
    }

    Ok(TargetID {
        id: tokens[0].to_string(),
        name: tokens[1].to_string(),
    })
}

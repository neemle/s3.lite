//! PORT OF go-src/internal/event/targetid.go (74 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// TargetID - holds identification and name strings of notification target.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TargetID {
    pub ID: String,
    pub Name: String,
}

impl std::fmt::Display for TargetID {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.String())
    }
}

// TargetID is encoded as its string form in JSON (MarshalJSON/UnmarshalJSON).
impl Serialize for TargetID {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.String())
    }
}

impl<'de> Deserialize<'de> for TargetID {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        parseTargetID(&s).map_err(serde::de::Error::custom)
    }
}

impl TargetID {
    // String - returns string representation.
    pub fn String(&self) -> String {
        self.ID.clone() + ":" + &self.Name
    }

    // ToARN - converts to ARN.
    pub fn ToARN(&self, region: &str) -> ARN {
        ARN { TargetID: self.clone(), region: region.to_string() }
    }

    // MarshalJSON - encodes to JSON data.
    pub fn MarshalJSON(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&self.String())?)
    }

    // UnmarshalJSON - decodes JSON data.
    pub fn UnmarshalJSON(&mut self, data: &[u8]) -> Result<()> {
        let s: String = serde_json::from_slice(data)?;

        let targetID = parseTargetID(&s)?;

        *self = targetID;
        Ok(())
    }
}

// parseTargetID - parses string to TargetID.
pub fn parseTargetID(s: &str) -> Result<TargetID> {
    let tokens: Vec<&str> = s.split(':').collect();
    if tokens.len() != 2 {
        return Err(anyhow!("invalid TargetID format '{}'", s));
    }

    Ok(TargetID {
        ID: tokens[0].to_string(),
        Name: tokens[1].to_string(),
    })
}

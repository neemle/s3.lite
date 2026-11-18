//! PORT OF go-src/internal/event/targetid.go (74 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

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

    // MarshalJSON - encodes to JSON data.
    pub fn marshal_json(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&self.string())?)
    }

    // UnmarshalJSON - decodes JSON data.
    pub fn unmarshal_json(&mut self, data: &[u8]) -> Result<()> {
        let text: String = serde_json::from_slice(data)?;

        let target_id = parse_target_id(&text)?;

        *self = target_id;
        Ok(())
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

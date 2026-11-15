//! PORT OF go-src/internal/event/arn.go (84 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// ARN - SQS resource name representation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct ARN {
    pub TargetID: TargetID,
    pub region: String,
}

impl std::fmt::Display for ARN {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.String())
    }
}

// ARN is encoded as its string form in XML (MarshalXML/UnmarshalXML).
impl Serialize for ARN {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.String())
    }
}

impl<'de> Deserialize<'de> for ARN {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        parseARN(&s).map_err(serde::de::Error::custom)
    }
}

impl ARN {
    // String - returns string representation.
    pub fn String(&self) -> String {
        if self.TargetID.ID == "" && self.TargetID.Name == "" && self.region == "" {
            return "".to_string();
        }

        "arn:minio:sqs:".to_string() + &self.region + ":" + &self.TargetID.String()
    }

    // MarshalXML - encodes to XML data.
    // TODO(port): Go takes (*xml.Encoder, xml.StartElement); here returns the encoded element text content.
    pub fn MarshalXML(&self, start: &str) -> Result<String> {
        Ok(format!("<{0}>{1}</{0}>", start, self.String()))
    }

    // UnmarshalXML - decodes XML data.
    // TODO(port): Go takes (*xml.Decoder, xml.StartElement); here takes the already-decoded element text.
    pub fn UnmarshalXML(&mut self, s: &str) -> Result<()> {
        let parsedARN = parseARN(s)?;

        *self = parsedARN;
        Ok(())
    }
}

// parseARN - parses string to ARN.
pub fn parseARN(s: &str) -> Result<ARN> {
    // ARN must be in the format of arn:minio:sqs:<REGION>:<ID>:<TYPE>
    if !s.starts_with("arn:minio:sqs:") {
        return Err(ErrInvalidARN { ARN: s.to_string() }.into());
    }

    let tokens: Vec<&str> = s.split(':').collect();
    if tokens.len() != 6 {
        return Err(ErrInvalidARN { ARN: s.to_string() }.into());
    }

    if tokens[4] == "" || tokens[5] == "" {
        return Err(ErrInvalidARN { ARN: s.to_string() }.into());
    }

    Ok(ARN {
        region: tokens[3].to_string(),
        TargetID: TargetID {
            ID: tokens[4].to_string(),
            Name: tokens[5].to_string(),
        },
    })
}

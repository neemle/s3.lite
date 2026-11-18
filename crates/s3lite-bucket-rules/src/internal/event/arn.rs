//! PORT OF go-src/internal/event/arn.go (84 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// ARN - SQS resource name representation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct ARN {
    pub target_id: TargetID,
    pub region: String,
}

impl std::fmt::Display for ARN {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}

// ARN is encoded as its string form in XML (MarshalXML/UnmarshalXML).
impl Serialize for ARN {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.string())
    }
}

impl<'de> Deserialize<'de> for ARN {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        parse_arn(&text).map_err(serde::de::Error::custom)
    }
}

impl ARN {
    // String - returns string representation.
    pub fn string(&self) -> String {
        if self.target_id.id == "" && self.target_id.name == "" && self.region == "" {
            return String::new();
        }

        "arn:minio:sqs:".to_string() + &self.region + ":" + &self.target_id.string()
    }

    // MarshalXML - encodes to XML data.
    // TODO(port): Go takes (*xml.Encoder, xml.StartElement); here returns the encoded element text content.
    pub fn marshal_xml(&self, start: &str) -> Result<String> {
        Ok(format!("<{0}>{1}</{0}>", start, self.string()))
    }

    // UnmarshalXML - decodes XML data.
    // TODO(port): Go takes (*xml.Decoder, xml.StartElement); here takes the already-decoded element text.
    pub fn unmarshal_xml(&mut self, text: &str) -> Result<()> {
        let parsed_arn = parse_arn(text)?;

        *self = parsed_arn;
        Ok(())
    }
}

// parseARN - parses string to ARN.
pub fn parse_arn(text: &str) -> Result<ARN> {
    // ARN must be in the format of arn:minio:sqs:<REGION>:<ID>:<TYPE>
    if !text.starts_with("arn:minio:sqs:") {
        return Err(ErrInvalidARN { arn: text.to_string() }.into());
    }

    let tokens: Vec<&str> = text.split(':').collect();
    if tokens.len() != 6 {
        return Err(ErrInvalidARN { arn: text.to_string() }.into());
    }

    if tokens[4] == "" || tokens[5] == "" {
        return Err(ErrInvalidARN { arn: text.to_string() }.into());
    }

    Ok(ARN {
        region: tokens[3].to_string(),
        target_id: TargetID {
            id: tokens[4].to_string(),
            name: tokens[5].to_string(),
        },
    })
}

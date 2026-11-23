use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------------------------
// Minimal shim of Go's encoding/xml (Decoder/Encoder/Marshaler/Unmarshaler) used by every file in
// this package so that the custom UnmarshalXML / MarshalXML methods can be ported line by line.
// TODO(port): replace with a crate-wide encoding/xml shim if one appears in another chunk.
// ---------------------------------------------------------------------------------------------

/// encoding/xml.Name
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "xml_Name")]
pub struct XmlName {
    #[serde(rename = "Space")]
    pub space: String,
    #[serde(rename = "Local")]
    pub local: String,
}

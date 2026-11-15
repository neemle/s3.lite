//! PORT OF go-src/internal/bucket/lifecycle/tag.go (101 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// Tag - a tag for a lifecycle configuration Rule filter.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Tag {
    pub XMLName: xml_Name, // `xml:"Tag"`
    pub Key: String,       // `xml:"Key,omitempty"`
    pub Value: String,     // `xml:"Value,omitempty"`
}

pub fn errInvalidTagKey() -> anyhow::Error {
    Errorf("The TagKey you have provided is invalid".to_string())
}
pub fn errInvalidTagValue() -> anyhow::Error {
    Errorf("The TagValue you have provided is invalid".to_string())
}

pub fn errDuplicatedXMLTag() -> anyhow::Error {
    Errorf("duplicated XML Tag".to_string())
}
pub fn errUnknownXMLTag() -> anyhow::Error {
    Errorf("unknown XML Tag".to_string())
}

impl xml_Unmarshaler for Tag {
    /// UnmarshalXML - decodes XML data.
    fn UnmarshalXML(&mut self, d: &mut xml_Decoder, start: &xml_StartElement) -> Result<()> {
        let tag = self;
        let (mut keyAlreadyParsed, mut valueAlreadyParsed) = (false, false);
        loop {
            // Read tokens from the XML document in a stream.
            let t = match d.Token() {
                Ok(t) => t,
                Err(err) => {
                    if xml_IsEOF(&err) {
                        break;
                    }
                    return Err(err);
                }
            };

            if let xml_Token::StartElement(se) = t {
                let mut s = String::new();
                d.DecodeElement(&mut s, &se)?;
                match se.Name.Local.as_str() {
                    "Key" => {
                        if keyAlreadyParsed {
                            return Err(errDuplicatedXMLTag());
                        }
                        tag.Key = s;
                        keyAlreadyParsed = true;
                    }
                    "Value" => {
                        if valueAlreadyParsed {
                            return Err(errDuplicatedXMLTag());
                        }
                        tag.Value = s;
                        valueAlreadyParsed = true;
                    }
                    _ => {
                        return Err(errUnknownXMLTag());
                    }
                }
            }
        }

        Ok(())
    }
}

impl xml_Marshaler for Tag {
    /// default (reflection based) encoding of Tag
    fn MarshalXML(&self, e: &mut xml_Encoder, start: xml_StartElement) -> Result<()> {
        e.EncodeStart(&start)?;
        if self.Key != "" {
            e.EncodeElement(&self.Key, xml_Start("Key"))?;
        }
        if self.Value != "" {
            e.EncodeElement(&self.Value, xml_Start("Value"))?;
        }
        e.EncodeEnd(&start.Name)
    }
}

impl Tag {
    pub fn String(&self) -> String {
        self.Key.clone() + "=" + &self.Value
    }

    /// IsEmpty returns whether this tag is empty or not.
    pub fn IsEmpty(&self) -> bool {
        self.Key == ""
    }

    /// Validate checks this tag.
    pub fn Validate(&self) -> Result<()> {
        if self.Key.len() == 0 || self.Key.chars().count() > 128 {
            return Err(errInvalidTagKey());
        }

        if self.Value.chars().count() > 256 {
            return Err(errInvalidTagValue());
        }

        Ok(())
    }
}

impl std::fmt::Display for Tag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.String())
    }
}

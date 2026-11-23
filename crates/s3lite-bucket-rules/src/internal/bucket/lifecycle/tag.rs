//! PORT OF go-src/internal/bucket/lifecycle/tag.go (101 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::internal::bucket::lifecycle::error::{
    XmlDecoder, XmlEncoder, XmlMarshaler, XmlName, XmlStartElement, XmlUnmarshaler, errorf,
    xml_start,
};
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// Tag - a tag for a lifecycle configuration Rule filter.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Tag {
    #[serde(rename = "XMLName")]
    pub xml_name: XmlName, // `xml:"Tag"`
    #[serde(rename = "Key")]
    pub key: String,       // `xml:"Key,omitempty"`
    #[serde(rename = "Value")]
    pub value: String,     // `xml:"Value,omitempty"`
}

pub(crate) fn err_invalid_tag_key() -> anyhow::Error {
    errorf("The TagKey you have provided is invalid".to_string())
}
pub(crate) fn err_invalid_tag_value() -> anyhow::Error {
    errorf("The TagValue you have provided is invalid".to_string())
}

pub(crate) fn err_duplicated_xml_tag() -> anyhow::Error {
    errorf("duplicated XML Tag".to_string())
}
pub(crate) fn err_unknown_xml_tag() -> anyhow::Error {
    errorf("unknown XML Tag".to_string())
}

impl XmlUnmarshaler for Tag {
    /// UnmarshalXML - decodes XML data.
    fn unmarshal_xml(&mut self, decoder: &mut XmlDecoder, _start: &XmlStartElement) -> Result<()> {
        let (mut key_already_parsed, mut value_already_parsed) = (false, false);
        while let Some(se) = decoder.next_start() {
            let text = decoder.element_text();
            let (field, already_parsed) = match se.name.local.as_str() {
                "Key" => (&mut self.key, &mut key_already_parsed),
                "Value" => (&mut self.value, &mut value_already_parsed),
                _ => return Err(err_unknown_xml_tag()),
            };
            if *already_parsed {
                return Err(err_duplicated_xml_tag());
            }
            *field = text;
            *already_parsed = true;
        }

        Ok(())
    }
}

impl XmlMarshaler for Tag {
    /// default (reflection based) encoding of Tag
    fn marshal_xml(&self, encoder: &mut XmlEncoder, start: XmlStartElement) {
        encoder.encode_start(&start);
        if self.key != "" {
            encoder.encode_element(&self.key, xml_start("Key"));
        }
        if self.value != "" {
            encoder.encode_element(&self.value, xml_start("Value"));
        }
        encoder.encode_end(&start.name)
    }
}

impl Tag {
    pub fn string(&self) -> String {
        self.key.clone() + "=" + &self.value
    }

    /// IsEmpty returns whether this tag is empty or not.
    pub fn is_blank(&self) -> bool {
        self.key == ""
    }

    /// Validate checks this tag.
    pub fn ensure_valid(&self) -> Result<()> {
        if self.key.len() == 0 || self.key.chars().count() > 128 {
            return Err(err_invalid_tag_key());
        }

        if self.value.chars().count() > 256 {
            return Err(err_invalid_tag_value());
        }

        Ok(())
    }
}

impl std::fmt::Display for Tag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}

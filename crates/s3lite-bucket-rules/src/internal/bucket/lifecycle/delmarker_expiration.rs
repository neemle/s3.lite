//! PORT OF go-src/internal/bucket/lifecycle/delmarker-expiration.go (74 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::internal::bucket::lifecycle::error::{
    XmlDecoder, XmlEncoder, XmlMarshaler, XmlName, XmlStartElement, XmlUnmarshaler, errorf,
    xml_start,
};
use crate::internal::bucket::lifecycle::lifecycle::{ObjectOpts, expected_expiry_time};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};

// Copyright (c) 2015-2024 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

pub(crate) fn err_invalid_days_del_marker_expiration() -> anyhow::Error {
    errorf("Days must be a positive integer with DelMarkerExpiration".to_string())
}

/// DelMarkerExpiration used to xml encode/decode ILM action by the same name
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DelMarkerExpiration {
    #[serde(rename = "XMLName")]
    pub xml_name: XmlName, // `xml:"DelMarkerExpiration"`
    #[serde(rename = "Days")]
    pub days: isize,       // `xml:"Days,omitempty"`
}

impl DelMarkerExpiration {
    /// Empty returns if a DelMarkerExpiration XML element is empty.
    /// Used to detect if lifecycle.Rule contained a DelMarkerExpiration element.
    pub fn empty(&self) -> bool {
        self.days == 0
    }
}

impl XmlUnmarshaler for DelMarkerExpiration {
    /// UnmarshalXML decodes a single XML element into a DelMarkerExpiration value
    fn unmarshal_xml(&mut self, dec: &mut XmlDecoder, start: &XmlStartElement) -> Result<()> {
        // type delMarkerExpiration DelMarkerExpiration
        let mut dexp = DelMarkerExpiration::default();
        dexp.xml_name = start.name.clone();
        while let Some(se) = dec.next_start() {
            match se.name.local.as_str() {
                "Days" => dec.decode_element(&mut dexp.days, &se)?,
                _ => dec.skip(),
            }
        }

        if dexp.days <= 0 {
            return Err(err_invalid_days_del_marker_expiration());
        }

        *self = dexp;
        Ok(())
    }
}

impl XmlMarshaler for DelMarkerExpiration {
    /// MarshalXML encodes a DelMarkerExpiration value into an XML element
    fn marshal_xml(&self, enc: &mut XmlEncoder, start: XmlStartElement) {
        if self.empty() {
            return;
        }

        // type delMarkerExpiration DelMarkerExpiration ; EncodeElement(delMarkerExpiration(de), start)
        enc.encode_start(&start);
        enc.encode_element(&self.days, xml_start("Days"));
        enc.encode_end(&start.name)
    }
}

impl DelMarkerExpiration {
    /// NextDue returns the upcoming DelMarkerExpiration date for the latest delete marker `object`.
    pub(crate) fn next_due(&self, object: &ObjectOpts) -> Timestamp {
        expected_expiry_time(object.mod_time, self.days)
    }
}

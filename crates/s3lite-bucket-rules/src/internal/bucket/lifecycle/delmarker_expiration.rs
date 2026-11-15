//! PORT OF go-src/internal/bucket/lifecycle/delmarker-expiration.go (74 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use chrono::{DateTime, Utc};

// Copyright (c) 2015-2024 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

pub fn errInvalidDaysDelMarkerExpiration() -> anyhow::Error {
    Errorf("Days must be a positive integer with DelMarkerExpiration".to_string())
}

/// DelMarkerExpiration used to xml encode/decode ILM action by the same name
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DelMarkerExpiration {
    pub XMLName: xml_Name, // `xml:"DelMarkerExpiration"`
    pub Days: isize,       // `xml:"Days,omitempty"`
}

impl DelMarkerExpiration {
    /// Empty returns if a DelMarkerExpiration XML element is empty.
    /// Used to detect if lifecycle.Rule contained a DelMarkerExpiration element.
    pub fn Empty(&self) -> bool {
        self.Days == 0
    }
}

impl xml_Unmarshaler for DelMarkerExpiration {
    /// UnmarshalXML decodes a single XML element into a DelMarkerExpiration value
    fn UnmarshalXML(&mut self, dec: &mut xml_Decoder, start: &xml_StartElement) -> Result<()> {
        // type delMarkerExpiration DelMarkerExpiration
        let mut dexp = DelMarkerExpiration::default();
        dexp.XMLName = start.Name.clone();
        while let Some(se) = dec.NextStart()? {
            match se.Name.Local.as_str() {
                "Days" => dec.DecodeElement(&mut dexp.Days, &se)?,
                _ => dec.Skip()?,
            }
        }

        if dexp.Days <= 0 {
            return Err(errInvalidDaysDelMarkerExpiration());
        }

        *self = dexp;
        Ok(())
    }
}

impl xml_Marshaler for DelMarkerExpiration {
    /// MarshalXML encodes a DelMarkerExpiration value into an XML element
    fn MarshalXML(&self, enc: &mut xml_Encoder, start: xml_StartElement) -> Result<()> {
        if self.Empty() {
            return Ok(());
        }

        // type delMarkerExpiration DelMarkerExpiration ; EncodeElement(delMarkerExpiration(de), start)
        enc.EncodeStart(&start)?;
        if self.Days != 0 {
            enc.EncodeElement(&self.Days, xml_Start("Days"))?;
        }
        enc.EncodeEnd(&start.Name)
    }
}

impl DelMarkerExpiration {
    /// NextDue returns upcoming DelMarkerExpiration date for obj if
    /// applicable, returns false otherwise.
    pub fn NextDue(&self, obj: &ObjectOpts) -> (Timestamp, bool) {
        if !obj.IsLatest || !obj.DeleteMarker {
            return (zeroTime(), false);
        }

        (ExpectedExpiryTime(obj.ModTime, self.Days), true)
    }
}

//! PORT OF go-src/internal/bucket/lifecycle/noncurrentversion.go (156 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use chrono::{DateTime, Utc};

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// NoncurrentVersionExpiration - an action for lifecycle configuration rule.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NoncurrentVersionExpiration {
    pub XMLName: xml_Name,                   // `xml:"NoncurrentVersionExpiration"`
    pub NoncurrentDays: ExpirationDays,      // `xml:"NoncurrentDays,omitempty"`
    pub NewerNoncurrentVersions: isize,      // `xml:"NewerNoncurrentVersions,omitempty"`
    pub set: bool,
}

impl xml_Marshaler for NoncurrentVersionExpiration {
    /// MarshalXML if non-current days not set to non zero value
    fn MarshalXML(&self, e: &mut xml_Encoder, start: xml_StartElement) -> Result<()> {
        if self.IsNull() {
            return Ok(());
        }
        // type noncurrentVersionExpirationWrapper NoncurrentVersionExpiration
        e.EncodeStart(&start)?;
        if self.NoncurrentDays.0 != 0 {
            e.EncodeElement(&self.NoncurrentDays, xml_Start("NoncurrentDays"))?;
        }
        if self.NewerNoncurrentVersions != 0 {
            e.EncodeElement(&self.NewerNoncurrentVersions, xml_Start("NewerNoncurrentVersions"))?;
        }
        e.EncodeEnd(&start.Name)
    }
}

impl xml_Unmarshaler for NoncurrentVersionExpiration {
    /// UnmarshalXML decodes NoncurrentVersionExpiration
    fn UnmarshalXML(&mut self, d: &mut xml_Decoder, startElement: &xml_StartElement) -> Result<()> {
        // To handle xml with MaxNoncurrentVersions from older s3.lite releases.
        // note: only one of MaxNoncurrentVersions or NewerNoncurrentVersions would be present.
        struct noncurrentExpiration {
            XMLName: xml_Name,                // `xml:"NoncurrentVersionExpiration"`
            NoncurrentDays: ExpirationDays,   // `xml:"NoncurrentDays,omitempty"`
            NewerNoncurrentVersions: isize,   // `xml:"NewerNoncurrentVersions,omitempty"`
            MaxNoncurrentVersions: isize,     // `xml:"MaxNoncurrentVersions,omitempty"`
        }

        let mut val = noncurrentExpiration {
            XMLName: startElement.Name.clone(),
            NoncurrentDays: ExpirationDays::default(),
            NewerNoncurrentVersions: 0,
            MaxNoncurrentVersions: 0,
        };
        while let Some(se) = d.NextStart()? {
            match se.Name.Local.as_str() {
                "NoncurrentDays" => d.DecodeElement(&mut val.NoncurrentDays, &se)?,
                "NewerNoncurrentVersions" => d.DecodeElement(&mut val.NewerNoncurrentVersions, &se)?,
                "MaxNoncurrentVersions" => d.DecodeElement(&mut val.MaxNoncurrentVersions, &se)?,
                _ => d.Skip()?,
            }
        }
        if val.MaxNoncurrentVersions > 0 {
            val.NewerNoncurrentVersions = val.MaxNoncurrentVersions;
        }
        *self = NoncurrentVersionExpiration {
            XMLName: val.XMLName,
            NoncurrentDays: val.NoncurrentDays,
            NewerNoncurrentVersions: val.NewerNoncurrentVersions,
            set: false,
        };
        self.set = true;
        Ok(())
    }
}

impl NoncurrentVersionExpiration {
    /// IsNull returns if both NoncurrentDays and NoncurrentVersions are empty
    pub fn IsNull(&self) -> bool {
        self.IsDaysNull() && self.NewerNoncurrentVersions == 0
    }

    /// IsDaysNull returns true if days field is null
    pub fn IsDaysNull(&self) -> bool {
        self.NoncurrentDays == ExpirationDays(0)
    }

    /// Validate returns an error with wrong value
    pub fn Validate(&self) -> Result<()> {
        if !self.set {
            return Ok(());
        }
        let val = self.NoncurrentDays.0;
        if val == 0 && self.NewerNoncurrentVersions == 0 {
            // both fields can't be zero
            return Err(errXMLNotWellFormed());
        } else if val < 0 || self.NewerNoncurrentVersions < 0 {
            // negative values are not supported
            return Err(errXMLNotWellFormed());
        }
        Ok(())
    }
}

/// NoncurrentVersionTransition - an action for lifecycle configuration rule.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NoncurrentVersionTransition {
    pub NoncurrentDays: TransitionDays, // `xml:"NoncurrentDays"`
    pub StorageClass: String,           // `xml:"StorageClass"`
    pub set: bool,
}

impl xml_Marshaler for NoncurrentVersionTransition {
    /// MarshalXML is extended to leave out
    /// <NoncurrentVersionTransition></NoncurrentVersionTransition> tags
    fn MarshalXML(&self, e: &mut xml_Encoder, start: xml_StartElement) -> Result<()> {
        if self.IsNull() {
            return Ok(());
        }
        // type noncurrentVersionTransitionWrapper NoncurrentVersionTransition
        e.EncodeStart(&start)?;
        e.EncodeElement(&self.NoncurrentDays, xml_Start("NoncurrentDays"))?;
        e.EncodeElement(&self.StorageClass, xml_Start("StorageClass"))?;
        e.EncodeEnd(&start.Name)
    }
}

impl xml_Unmarshaler for NoncurrentVersionTransition {
    /// UnmarshalXML decodes NoncurrentVersionExpiration
    fn UnmarshalXML(&mut self, d: &mut xml_Decoder, startElement: &xml_StartElement) -> Result<()> {
        // type noncurrentVersionTransitionWrapper NoncurrentVersionTransition
        let mut val = NoncurrentVersionTransition::default();
        while let Some(se) = d.NextStart()? {
            match se.Name.Local.as_str() {
                "NoncurrentDays" => d.DecodeElement(&mut val.NoncurrentDays, &se)?,
                "StorageClass" => d.DecodeElement(&mut val.StorageClass, &se)?,
                _ => d.Skip()?,
            }
        }
        *self = val;
        self.set = true;
        Ok(())
    }
}

impl NoncurrentVersionTransition {
    /// IsNull returns true if NoncurrentTransition doesn't refer to any storage-class.
    /// Note: It supports immediate transition, i.e zero noncurrent days.
    pub fn IsNull(&self) -> bool {
        self.StorageClass == ""
    }

    /// Validate returns an error with wrong value
    pub fn Validate(&self) -> Result<()> {
        if !self.set {
            return Ok(());
        }
        if self.StorageClass == "" {
            return Err(errXMLNotWellFormed());
        }
        Ok(())
    }

    /// NextDue returns upcoming NoncurrentVersionTransition date for obj if
    /// applicable, returns false otherwise.
    pub fn NextDue(&self, obj: &ObjectOpts) -> (Timestamp, bool) {
        if obj.IsLatest || self.StorageClass == "" {
            return (zeroTime(), false);
        }
        // Days == 0 indicates immediate tiering, i.e object is eligible for tiering since it became noncurrent.
        if self.NoncurrentDays.0 == 0 {
            return (obj.SuccessorModTime, true);
        }
        (ExpectedExpiryTime(obj.SuccessorModTime, self.NoncurrentDays.0), true)
    }
}

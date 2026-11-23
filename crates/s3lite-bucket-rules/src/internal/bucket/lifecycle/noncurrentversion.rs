//! PORT OF go-src/internal/bucket/lifecycle/noncurrentversion.go (156 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::internal::bucket::lifecycle::error::{
    XmlDecoder, XmlEncoder, XmlMarshaler, XmlName, XmlStartElement, XmlUnmarshaler, xml_start,
};
use crate::internal::bucket::lifecycle::expiration::ExpirationDays;
use crate::internal::bucket::lifecycle::lifecycle::{ObjectOpts, err_xml_not_well_formed, expected_expiry_time};
use crate::internal::bucket::lifecycle::transition::TransitionDays;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// NoncurrentVersionExpiration - an action for lifecycle configuration rule.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NoncurrentVersionExpiration {
    #[serde(rename = "XMLName")]
    pub xml_name: XmlName,                   // `xml:"NoncurrentVersionExpiration"`
    #[serde(rename = "NoncurrentDays")]
    pub noncurrent_days: ExpirationDays,      // `xml:"NoncurrentDays,omitempty"`
    #[serde(rename = "NewerNoncurrentVersions")]
    pub newer_noncurrent_versions: isize,      // `xml:"NewerNoncurrentVersions,omitempty"`
    pub set: bool,
}

impl XmlMarshaler for NoncurrentVersionExpiration {
    /// MarshalXML if non-current days not set to non zero value
    fn marshal_xml(&self, encoder: &mut XmlEncoder, start: XmlStartElement) {
        if self.is_null() {
            return;
        }
        // type noncurrentVersionExpirationWrapper NoncurrentVersionExpiration
        encoder.encode_start(&start);
        if self.noncurrent_days.0 != 0 {
            encoder.encode_element(&self.noncurrent_days, xml_start("NoncurrentDays"));
        }
        if self.newer_noncurrent_versions != 0 {
            encoder.encode_element(&self.newer_noncurrent_versions, xml_start("NewerNoncurrentVersions"));
        }
        encoder.encode_end(&start.name)
    }
}

// To handle xml with MaxNoncurrentVersions from older s3.lite releases.
// note: only one of MaxNoncurrentVersions or NewerNoncurrentVersions would be present.
struct NoncurrentExpiration {
    xml_name: XmlName,              // `xml:"NoncurrentVersionExpiration"`
    noncurrent_days: ExpirationDays, // `xml:"NoncurrentDays,omitempty"`
    newer_noncurrent_versions: isize, // `xml:"NewerNoncurrentVersions,omitempty"`
    max_noncurrent_versions: isize,   // `xml:"MaxNoncurrentVersions,omitempty"`
}

impl XmlUnmarshaler for NoncurrentVersionExpiration {
    /// UnmarshalXML decodes NoncurrentVersionExpiration
    fn unmarshal_xml(&mut self, decoder: &mut XmlDecoder, start_element: &XmlStartElement) -> Result<()> {
        let mut value = NoncurrentExpiration {
            xml_name: start_element.name.clone(),
            noncurrent_days: ExpirationDays::default(),
            newer_noncurrent_versions: 0,
            max_noncurrent_versions: 0,
        };
        while let Some(se) = decoder.next_start() {
            match se.name.local.as_str() {
                "NoncurrentDays" => decoder.decode_element(&mut value.noncurrent_days, &se)?,
                "NewerNoncurrentVersions" => decoder.decode_element(&mut value.newer_noncurrent_versions, &se)?,
                "MaxNoncurrentVersions" => decoder.decode_element(&mut value.max_noncurrent_versions, &se)?,
                _ => decoder.skip(),
            }
        }
        if value.max_noncurrent_versions > 0 {
            value.newer_noncurrent_versions = value.max_noncurrent_versions;
        }
        *self = NoncurrentVersionExpiration {
            xml_name: value.xml_name,
            noncurrent_days: value.noncurrent_days,
            newer_noncurrent_versions: value.newer_noncurrent_versions,
            set: true,
        };
        Ok(())
    }
}

impl NoncurrentVersionExpiration {
    /// IsNull returns if both NoncurrentDays and NoncurrentVersions are empty
    pub fn is_null(&self) -> bool {
        self.is_days_null() && self.newer_noncurrent_versions == 0
    }

    /// IsDaysNull returns true if days field is null
    pub(crate) fn is_days_null(&self) -> bool {
        self.noncurrent_days == ExpirationDays(0)
    }

    /// Validate returns an error with wrong value
    pub fn ensure_valid(&self) -> Result<()> {
        if !self.set {
            return Ok(());
        }
        let value = self.noncurrent_days.0;
        if value == 0 && self.newer_noncurrent_versions == 0 {
            // both fields can't be zero
            return Err(err_xml_not_well_formed());
        } else if value < 0 || self.newer_noncurrent_versions < 0 {
            // negative values are not supported
            return Err(err_xml_not_well_formed());
        }
        Ok(())
    }
}

/// NoncurrentVersionTransition - an action for lifecycle configuration rule.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NoncurrentVersionTransition {
    #[serde(rename = "NoncurrentDays")]
    pub noncurrent_days: TransitionDays, // `xml:"NoncurrentDays"`
    #[serde(rename = "StorageClass")]
    pub storage_class: String,           // `xml:"StorageClass"`
    pub set: bool,
}

impl XmlMarshaler for NoncurrentVersionTransition {
    /// MarshalXML is extended to leave out
    /// <NoncurrentVersionTransition></NoncurrentVersionTransition> tags
    fn marshal_xml(&self, encoder: &mut XmlEncoder, start: XmlStartElement) {
        if self.is_null() {
            return;
        }
        // type noncurrentVersionTransitionWrapper NoncurrentVersionTransition
        encoder.encode_start(&start);
        encoder.encode_element(&self.noncurrent_days, xml_start("NoncurrentDays"));
        encoder.encode_element(&self.storage_class, xml_start("StorageClass"));
        encoder.encode_end(&start.name)
    }
}

impl XmlUnmarshaler for NoncurrentVersionTransition {
    /// UnmarshalXML decodes NoncurrentVersionExpiration
    fn unmarshal_xml(&mut self, decoder: &mut XmlDecoder, _start_element: &XmlStartElement) -> Result<()> {
        // type noncurrentVersionTransitionWrapper NoncurrentVersionTransition
        let mut value = NoncurrentVersionTransition::default();
        while let Some(se) = decoder.next_start() {
            match se.name.local.as_str() {
                "NoncurrentDays" => decoder.decode_element(&mut value.noncurrent_days, &se)?,
                "StorageClass" => value.storage_class = decoder.element_text(),
                _ => decoder.skip(),
            }
        }
        *self = value;
        self.set = true;
        Ok(())
    }
}

impl NoncurrentVersionTransition {
    /// IsNull returns true if NoncurrentTransition doesn't refer to any storage-class.
    /// Note: It supports immediate transition, i.e zero noncurrent days.
    pub fn is_null(&self) -> bool {
        self.storage_class == ""
    }

    /// Validate returns an error with wrong value
    pub fn ensure_valid(&self) -> Result<()> {
        if !self.set {
            return Ok(());
        }
        if self.storage_class == "" {
            return Err(err_xml_not_well_formed());
        }
        Ok(())
    }

    /// NextDue returns the upcoming NoncurrentVersionTransition date for the noncurrent version `object`;
    /// zero days mean immediate tiering, i.e the object is eligible since it became noncurrent.
    pub(crate) fn next_due(&self, object: &ObjectOpts) -> Timestamp {
        expected_expiry_time(object.successor_mod_time, self.noncurrent_days.0)
    }
}

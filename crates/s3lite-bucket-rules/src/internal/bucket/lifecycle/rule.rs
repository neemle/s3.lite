//! PORT OF go-src/internal/bucket/lifecycle/rule.go (194 lines)
#![warn(unused_must_use)]
use crate::internal::bucket::lifecycle::prefix;
use crate::internal::bucket::lifecycle::delmarker_expiration::DelMarkerExpiration;
use crate::internal::bucket::lifecycle::error::{
    XmlDecoder, XmlEncoder, XmlMarshaler, XmlName, XmlStartElement, XmlUnmarshaler, errorf,
    xml_start,
};
use crate::internal::bucket::lifecycle::expiration::Expiration;
use crate::internal::bucket::lifecycle::filter::Filter;
use crate::internal::bucket::lifecycle::lifecycle::err_xml_not_well_formed;
use crate::internal::bucket::lifecycle::noncurrentversion::{NoncurrentVersionExpiration, NoncurrentVersionTransition};
use crate::internal::bucket::lifecycle::prefix::Prefix;
use crate::internal::bucket::lifecycle::transition::Transition;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// Status represents lifecycle configuration status
pub type Status = String;

// Supported status types
pub const ENABLED: &str = "Enabled";
pub const DISABLED: &str = "Disabled";

/// Rule - a rule for lifecycle configuration.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Rule {
    #[serde(rename = "XMLName")]
    pub xml_name: XmlName,                                   // `xml:"Rule"`
    #[serde(rename = "ID")]
    pub id: String,                                          // `xml:"ID,omitempty"`
    #[serde(rename = "Status")]
    pub status: Status,                                      // `xml:"Status"`
    #[serde(rename = "Filter")]
    pub filter: Filter,                                      // `xml:"Filter,omitempty"`
    #[serde(rename = "Prefix")]
    pub prefix: Prefix,                                      // `xml:"Prefix,omitempty"`
    #[serde(rename = "Expiration")]
    pub expiration: Expiration,                              // `xml:"Expiration,omitempty"`
    #[serde(rename = "Transition")]
    pub transition: Transition,                              // `xml:"Transition,omitempty"`
    #[serde(rename = "DelMarkerExpiration")]
    pub del_marker_expiration: DelMarkerExpiration,            // `xml:"DelMarkerExpiration,omitempty"`
    // FIXME: add a type to catch unsupported AbortIncompleteMultipartUpload AbortIncompleteMultipartUpload `xml:"AbortIncompleteMultipartUpload,omitempty"`
    #[serde(rename = "NoncurrentVersionExpiration")]
    pub noncurrent_version_expiration: NoncurrentVersionExpiration, // `xml:"NoncurrentVersionExpiration,omitempty"`
    #[serde(rename = "NoncurrentVersionTransition")]
    pub noncurrent_version_transition: NoncurrentVersionTransition, // `xml:"NoncurrentVersionTransition,omitempty"`
}

impl XmlUnmarshaler for Rule {
    /// default (reflection based) decoding of Rule
    fn unmarshal_xml(&mut self, decoder: &mut XmlDecoder, start: &XmlStartElement) -> Result<()> {
        self.xml_name = start.name.clone();
        while let Some(se) = decoder.next_start() {
            match se.name.local.as_str() {
                "ID" => self.id = decoder.element_text(),
                "Status" => self.status = decoder.element_text(),
                "Filter" => decoder.decode_element(&mut self.filter, &se)?,
                "Prefix" => self.prefix = Prefix::of(decoder.element_text()),
                "Expiration" => decoder.decode_element(&mut self.expiration, &se)?,
                "Transition" => decoder.decode_element(&mut self.transition, &se)?,
                "DelMarkerExpiration" => decoder.decode_element(&mut self.del_marker_expiration, &se)?,
                "NoncurrentVersionExpiration" => decoder.decode_element(&mut self.noncurrent_version_expiration, &se)?,
                "NoncurrentVersionTransition" => decoder.decode_element(&mut self.noncurrent_version_transition, &se)?,
                _ => decoder.skip(),
            }
        }
        Ok(())
    }
}

impl XmlMarshaler for Rule {
    /// default (reflection based) encoding of Rule
    fn marshal_xml(&self, encoder: &mut XmlEncoder, start: XmlStartElement) {
        encoder.encode_start(&start);
        if self.id != "" {
            encoder.encode_element(&self.id, xml_start("ID"));
        }
        encoder.encode_element(&self.status, xml_start("Status"));
        encoder.encode_element(&self.filter, xml_start("Filter"));
        encoder.encode_element(&self.prefix, xml_start("Prefix"));
        encoder.encode_element(&self.expiration, xml_start("Expiration"));
        encoder.encode_element(&self.transition, xml_start("Transition"));
        encoder.encode_element(&self.del_marker_expiration, xml_start("DelMarkerExpiration"));
        encoder.encode_element(&self.noncurrent_version_expiration, xml_start("NoncurrentVersionExpiration"));
        encoder.encode_element(&self.noncurrent_version_transition, xml_start("NoncurrentVersionTransition"));
        encoder.encode_end(&start.name)
    }
}

pub(crate) fn err_invalid_rule_id() -> anyhow::Error {
    errorf("ID length is limited to 255 characters".to_string())
}
pub(crate) fn err_empty_rule_status() -> anyhow::Error {
    errorf("Status should not be empty".to_string())
}
pub(crate) fn err_invalid_rule_status() -> anyhow::Error {
    errorf("Status must be set to either Enabled or Disabled".to_string())
}
pub(crate) fn err_invalid_rule_del_marker_expiration() -> anyhow::Error {
    errorf("Rule with DelMarkerExpiration cannot have tags based filtering".to_string())
}

impl Rule {
    /// validateID - checks if ID is valid or not.
    pub(crate) fn validate_id(&self) -> Result<()> {
        if self.id.len() > 255 {
            return Err(err_invalid_rule_id());
        }
        Ok(())
    }

    /// validateStatus - checks if status is valid or not.
    pub(crate) fn validate_status(&self) -> Result<()> {
        // Status can't be empty
        if self.status.len() == 0 {
            return Err(err_empty_rule_status());
        }

        // Status must be one of Enabled or Disabled
        if self.status != ENABLED && self.status != DISABLED {
            return Err(err_invalid_rule_status());
        }
        Ok(())
    }

    pub(crate) fn validate_expiration(&self) -> Result<()> {
        self.expiration.ensure_valid()
    }

    pub(crate) fn validate_noncurrent_expiration(&self) -> Result<()> {
        self.noncurrent_version_expiration.ensure_valid()
    }

    pub(crate) fn validate_prefix_and_filter(&self) -> Result<()> {
        // In the now deprecated PutBucketLifecycle API, Rule had a mandatory Prefix element and there existed no Filter field.
        // See https://docs.aws.amazon.com/AmazonS3/latest/API/API_PutBucketLifecycle.html
        // In the newer PutBucketLifecycleConfiguration API, Rule has a prefix field that is deprecated, and there exists an optional
        // Filter field, and within it, an optional Prefix field.
        // See https://docs.aws.amazon.com/AmazonS3/latest/API/API_PutBucketLifecycleConfiguration.html
        // A valid rule could be a pre-existing one created using the now deprecated PutBucketLifecycle.
        // Or, a valid rule could also be either a pre-existing or a new rule that is created using PutBucketLifecycleConfiguration.
        // Prefix validation below may check that either Rule.Prefix or Rule.Filter.Prefix exist but not both.
        // Here, we assume the pre-existing rule created using PutBucketLifecycle API is already valid and won't fail the validation if Rule.Prefix is empty.

        if self.prefix.set && !self.filter.is_blank() && self.filter.prefix.set {
            return Err(err_xml_not_well_formed());
        }

        if self.filter.set {
            return self.filter.ensure_valid();
        }
        Ok(())
    }

    pub(crate) fn validate_transition(&self) -> Result<()> {
        self.transition.ensure_valid()
    }

    pub(crate) fn validate_noncurrent_transition(&self) -> Result<()> {
        self.noncurrent_version_transition.ensure_valid()
    }

    /// GetPrefix - a rule can either have prefix under <rule></rule>, <filter></filter>
    /// or under <filter><and></and></filter>. This method returns the prefix from the
    /// location where it is available.
    pub fn get_prefix(&self) -> String {
        let prefix = self.prefix.string();
        if prefix != "" {
            return prefix;
        }
        let prefix = self.filter.prefix.string();
        if prefix != "" {
            return prefix;
        }
        let prefix = self.filter.and.prefix.string();
        if prefix != "" {
            return prefix;
        }
        String::new()
    }

    /// Validate - validates the rule element
    pub fn ensure_valid(&self) -> Result<()> {
        self.validate_id()?;
        self.validate_status()?;
        self.validate_expiration()?;
        self.validate_noncurrent_expiration()?;
        self.validate_prefix_and_filter()?;
        self.validate_transition()?;
        self.validate_noncurrent_transition()?;
        if (!self.filter.tag.is_blank() || self.filter.and.tags.len() != 0) && !self.del_marker_expiration.empty() {
            return Err(err_invalid_rule_del_marker_expiration());
        }
        if !self.expiration.set
            && !self.transition.set
            && !self.noncurrent_version_expiration.set
            && !self.noncurrent_version_transition.set
            && self.del_marker_expiration.empty()
        {
            return Err(err_xml_not_well_formed());
        }
        Ok(())
    }

    /// CloneNonTransition - returns a clone of the object containing non transition rules
    pub fn clone_non_transition(&self) -> Rule {
        Rule {
            xml_name: self.xml_name.clone(),
            id: self.id.clone(),
            status: self.status.clone(),
            filter: self.filter.clone(),
            prefix: self.prefix.clone(),
            expiration: self.expiration.clone(),
            noncurrent_version_expiration: self.noncurrent_version_expiration.clone(),
            ..Default::default()
        }
    }
}

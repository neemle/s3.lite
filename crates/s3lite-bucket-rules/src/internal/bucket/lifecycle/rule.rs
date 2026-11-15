//! PORT OF go-src/internal/bucket/lifecycle/rule.go (194 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// Status represents lifecycle configuration status
pub type Status = String;

// Supported status types
pub const Enabled: &str = "Enabled";
pub const Disabled: &str = "Disabled";

/// Rule - a rule for lifecycle configuration.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Rule {
    pub XMLName: xml_Name,                                   // `xml:"Rule"`
    pub ID: String,                                          // `xml:"ID,omitempty"`
    pub Status: Status,                                      // `xml:"Status"`
    pub Filter: Filter,                                      // `xml:"Filter,omitempty"`
    pub Prefix: Prefix,                                      // `xml:"Prefix,omitempty"`
    pub Expiration: Expiration,                              // `xml:"Expiration,omitempty"`
    pub Transition: Transition,                              // `xml:"Transition,omitempty"`
    pub DelMarkerExpiration: DelMarkerExpiration,            // `xml:"DelMarkerExpiration,omitempty"`
    // FIXME: add a type to catch unsupported AbortIncompleteMultipartUpload AbortIncompleteMultipartUpload `xml:"AbortIncompleteMultipartUpload,omitempty"`
    pub NoncurrentVersionExpiration: NoncurrentVersionExpiration, // `xml:"NoncurrentVersionExpiration,omitempty"`
    pub NoncurrentVersionTransition: NoncurrentVersionTransition, // `xml:"NoncurrentVersionTransition,omitempty"`
}

impl xml_Unmarshaler for Rule {
    /// default (reflection based) decoding of Rule
    fn UnmarshalXML(&mut self, d: &mut xml_Decoder, start: &xml_StartElement) -> Result<()> {
        self.XMLName = start.Name.clone();
        while let Some(se) = d.NextStart()? {
            match se.Name.Local.as_str() {
                "ID" => d.DecodeElement(&mut self.ID, &se)?,
                "Status" => d.DecodeElement(&mut self.Status, &se)?,
                "Filter" => d.DecodeElement(&mut self.Filter, &se)?,
                "Prefix" => d.DecodeElement(&mut self.Prefix, &se)?,
                "Expiration" => d.DecodeElement(&mut self.Expiration, &se)?,
                "Transition" => d.DecodeElement(&mut self.Transition, &se)?,
                "DelMarkerExpiration" => d.DecodeElement(&mut self.DelMarkerExpiration, &se)?,
                "NoncurrentVersionExpiration" => d.DecodeElement(&mut self.NoncurrentVersionExpiration, &se)?,
                "NoncurrentVersionTransition" => d.DecodeElement(&mut self.NoncurrentVersionTransition, &se)?,
                _ => d.Skip()?,
            }
        }
        Ok(())
    }
}

impl xml_Marshaler for Rule {
    /// default (reflection based) encoding of Rule
    fn MarshalXML(&self, e: &mut xml_Encoder, start: xml_StartElement) -> Result<()> {
        e.EncodeStart(&start)?;
        if self.ID != "" {
            e.EncodeElement(&self.ID, xml_Start("ID"))?;
        }
        e.EncodeElement(&self.Status, xml_Start("Status"))?;
        e.EncodeElement(&self.Filter, xml_Start("Filter"))?;
        e.EncodeElement(&self.Prefix, xml_Start("Prefix"))?;
        e.EncodeElement(&self.Expiration, xml_Start("Expiration"))?;
        e.EncodeElement(&self.Transition, xml_Start("Transition"))?;
        e.EncodeElement(&self.DelMarkerExpiration, xml_Start("DelMarkerExpiration"))?;
        e.EncodeElement(&self.NoncurrentVersionExpiration, xml_Start("NoncurrentVersionExpiration"))?;
        e.EncodeElement(&self.NoncurrentVersionTransition, xml_Start("NoncurrentVersionTransition"))?;
        e.EncodeEnd(&start.Name)
    }
}

pub fn errInvalidRuleID() -> anyhow::Error {
    Errorf("ID length is limited to 255 characters".to_string())
}
pub fn errEmptyRuleStatus() -> anyhow::Error {
    Errorf("Status should not be empty".to_string())
}
pub fn errInvalidRuleStatus() -> anyhow::Error {
    Errorf("Status must be set to either Enabled or Disabled".to_string())
}
pub fn errInvalidRuleDelMarkerExpiration() -> anyhow::Error {
    Errorf("Rule with DelMarkerExpiration cannot have tags based filtering".to_string())
}

impl Rule {
    /// validateID - checks if ID is valid or not.
    pub fn validateID(&self) -> Result<()> {
        if self.ID.len() > 255 {
            return Err(errInvalidRuleID());
        }
        Ok(())
    }

    /// validateStatus - checks if status is valid or not.
    pub fn validateStatus(&self) -> Result<()> {
        // Status can't be empty
        if self.Status.len() == 0 {
            return Err(errEmptyRuleStatus());
        }

        // Status must be one of Enabled or Disabled
        if self.Status != Enabled && self.Status != Disabled {
            return Err(errInvalidRuleStatus());
        }
        Ok(())
    }

    pub fn validateExpiration(&self) -> Result<()> {
        self.Expiration.Validate()
    }

    pub fn validateNoncurrentExpiration(&self) -> Result<()> {
        self.NoncurrentVersionExpiration.Validate()
    }

    pub fn validatePrefixAndFilter(&self) -> Result<()> {
        // In the now deprecated PutBucketLifecycle API, Rule had a mandatory Prefix element and there existed no Filter field.
        // See https://docs.aws.amazon.com/AmazonS3/latest/API/API_PutBucketLifecycle.html
        // In the newer PutBucketLifecycleConfiguration API, Rule has a prefix field that is deprecated, and there exists an optional
        // Filter field, and within it, an optional Prefix field.
        // See https://docs.aws.amazon.com/AmazonS3/latest/API/API_PutBucketLifecycleConfiguration.html
        // A valid rule could be a pre-existing one created using the now deprecated PutBucketLifecycle.
        // Or, a valid rule could also be either a pre-existing or a new rule that is created using PutBucketLifecycleConfiguration.
        // Prefix validation below may check that either Rule.Prefix or Rule.Filter.Prefix exist but not both.
        // Here, we assume the pre-existing rule created using PutBucketLifecycle API is already valid and won't fail the validation if Rule.Prefix is empty.

        if self.Prefix.set && !self.Filter.IsEmpty() && self.Filter.Prefix.set {
            return Err(errXMLNotWellFormed());
        }

        if self.Filter.set {
            return self.Filter.Validate();
        }
        Ok(())
    }

    pub fn validateTransition(&self) -> Result<()> {
        self.Transition.Validate()
    }

    pub fn validateNoncurrentTransition(&self) -> Result<()> {
        self.NoncurrentVersionTransition.Validate()
    }

    /// GetPrefix - a rule can either have prefix under <rule></rule>, <filter></filter>
    /// or under <filter><and></and></filter>. This method returns the prefix from the
    /// location where it is available.
    pub fn GetPrefix(&self) -> String {
        let p = self.Prefix.String();
        if p != "" {
            return p;
        }
        let p = self.Filter.Prefix.String();
        if p != "" {
            return p;
        }
        let p = self.Filter.And.Prefix.String();
        if p != "" {
            return p;
        }
        String::new()
    }

    /// Tags - a rule can either have tag under <filter></filter> or under
    /// <filter><and></and></filter>. This method returns all the tags from the
    /// rule in the format tag1=value1&tag2=value2
    pub fn Tags(&self) -> String {
        if !self.Filter.Tag.IsEmpty() {
            return self.Filter.Tag.String();
        }
        if self.Filter.And.Tags.len() != 0 {
            let mut buf = String::new();
            for t in &self.Filter.And.Tags {
                if buf.len() > 0 {
                    buf.push_str("&");
                }
                buf.push_str(&t.String());
            }
            return buf;
        }
        String::new()
    }

    /// Validate - validates the rule element
    pub fn Validate(&self) -> Result<()> {
        self.validateID()?;
        self.validateStatus()?;
        self.validateExpiration()?;
        self.validateNoncurrentExpiration()?;
        self.validatePrefixAndFilter()?;
        self.validateTransition()?;
        self.validateNoncurrentTransition()?;
        if (!self.Filter.Tag.IsEmpty() || self.Filter.And.Tags.len() != 0) && !self.DelMarkerExpiration.Empty() {
            return Err(errInvalidRuleDelMarkerExpiration());
        }
        if !self.Expiration.set
            && !self.Transition.set
            && !self.NoncurrentVersionExpiration.set
            && !self.NoncurrentVersionTransition.set
            && self.DelMarkerExpiration.Empty()
        {
            return Err(errXMLNotWellFormed());
        }
        Ok(())
    }

    /// CloneNonTransition - returns a clone of the object containing non transition rules
    pub fn CloneNonTransition(&self) -> Rule {
        Rule {
            XMLName: self.XMLName.clone(),
            ID: self.ID.clone(),
            Status: self.Status.clone(),
            Filter: self.Filter.clone(),
            Prefix: self.Prefix.clone(),
            Expiration: self.Expiration.clone(),
            NoncurrentVersionExpiration: self.NoncurrentVersionExpiration.clone(),
            ..Default::default()
        }
    }
}

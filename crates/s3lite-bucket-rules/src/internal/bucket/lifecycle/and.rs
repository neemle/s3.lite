//! PORT OF go-src/internal/bucket/lifecycle/and.go (105 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

pub fn errDuplicateTagKey() -> anyhow::Error {
    Errorf("Duplicate Tag Keys are not allowed".to_string())
}

/// And - a tag to combine a prefix and multiple tags for lifecycle configuration rule.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct And {
    pub XMLName: xml_Name,             // `xml:"And"`
    pub ObjectSizeGreaterThan: i64,    // `xml:"ObjectSizeGreaterThan,omitempty"`
    pub ObjectSizeLessThan: i64,       // `xml:"ObjectSizeLessThan,omitempty"`
    pub Prefix: Prefix,                // `xml:"Prefix,omitempty"`
    pub Tags: Vec<Tag>,                // `xml:"Tag,omitempty"`
}

impl xml_Unmarshaler for And {
    /// default (reflection based) decoding of And
    fn UnmarshalXML(&mut self, d: &mut xml_Decoder, start: &xml_StartElement) -> Result<()> {
        self.XMLName = start.Name.clone();
        while let Some(se) = d.NextStart()? {
            match se.Name.Local.as_str() {
                "ObjectSizeGreaterThan" => d.DecodeElement(&mut self.ObjectSizeGreaterThan, &se)?,
                "ObjectSizeLessThan" => d.DecodeElement(&mut self.ObjectSizeLessThan, &se)?,
                "Prefix" => d.DecodeElement(&mut self.Prefix, &se)?,
                "Tag" => {
                    let mut t = Tag::default();
                    d.DecodeElement(&mut t, &se)?;
                    self.Tags.push(t);
                }
                _ => d.Skip()?,
            }
        }
        Ok(())
    }
}

impl xml_Marshaler for And {
    /// default (reflection based) encoding of And
    fn MarshalXML(&self, e: &mut xml_Encoder, start: xml_StartElement) -> Result<()> {
        e.EncodeStart(&start)?;
        if self.ObjectSizeGreaterThan != 0 {
            e.EncodeElement(&self.ObjectSizeGreaterThan, xml_Start("ObjectSizeGreaterThan"))?;
        }
        if self.ObjectSizeLessThan != 0 {
            e.EncodeElement(&self.ObjectSizeLessThan, xml_Start("ObjectSizeLessThan"))?;
        }
        e.EncodeElement(&self.Prefix, xml_Start("Prefix"))?;
        for t in &self.Tags {
            e.EncodeElement(t, xml_Start("Tag"))?;
        }
        e.EncodeEnd(&start.Name)
    }
}

impl And {
    /// isEmpty returns true if Tags field is null
    pub fn isEmpty(&self) -> bool {
        self.Tags.len() == 0 && !self.Prefix.set && self.ObjectSizeGreaterThan == 0 && self.ObjectSizeLessThan == 0
    }

    /// Validate - validates the And field
    pub fn Validate(&self) -> Result<()> {
        // > This is used in a Lifecycle Rule Filter to apply a logical AND to two or more predicates.
        // ref: https://docs.aws.amazon.com/AmazonS3/latest/API/API_LifecycleRuleAndOperator.html
        // i.e, predCount >= 2
        let mut predCount: usize = 0;
        if self.Prefix.set {
            predCount += 1;
        }
        predCount += self.Tags.len();
        if self.ObjectSizeGreaterThan > 0 {
            predCount += 1;
        }
        if self.ObjectSizeLessThan > 0 {
            predCount += 1;
        }

        if predCount < 2 {
            return Err(errXMLNotWellFormed());
        }

        if self.ContainsDuplicateTag() {
            return Err(errDuplicateTagKey());
        }
        for t in &self.Tags {
            t.Validate()?;
        }

        if self.ObjectSizeGreaterThan < 0 || self.ObjectSizeLessThan < 0 {
            return Err(errXMLNotWellFormed());
        }
        Ok(())
    }

    /// ContainsDuplicateTag - returns true if duplicate keys are present in And
    pub fn ContainsDuplicateTag(&self) -> bool {
        let mut x: HashSet<String> = HashSet::with_capacity(self.Tags.len());

        for t in &self.Tags {
            if x.contains(&t.Key) {
                return true;
            }
            x.insert(t.Key.clone());
        }

        false
    }

    /// BySize returns true when sz satisfies a
    /// ObjectSizeLessThan/ObjectSizeGreaterthan or a logical AND of these predicates
    /// Note: And combines size and other predicates like Tags, Prefix, etc. This
    /// method applies exclusively to size predicates only.
    pub fn BySize(&self, sz: i64) -> bool {
        if self.ObjectSizeGreaterThan > 0 && sz <= self.ObjectSizeGreaterThan {
            return false;
        }
        if self.ObjectSizeLessThan > 0 && sz >= self.ObjectSizeLessThan {
            return false;
        }
        true
    }
}

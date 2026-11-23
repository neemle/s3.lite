//! PORT OF go-src/internal/bucket/lifecycle/and.go (105 lines)
#![warn(unused_must_use)]
use crate::internal::bucket::lifecycle::tag;
use crate::internal::bucket::lifecycle::error::{
    XmlDecoder, XmlEncoder, XmlMarshaler, XmlName, XmlStartElement, XmlUnmarshaler, errorf,
    xml_start,
};
use crate::internal::bucket::lifecycle::lifecycle::err_xml_not_well_formed;
use crate::internal::bucket::lifecycle::prefix::Prefix;
use crate::internal::bucket::lifecycle::tag::Tag;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

pub(crate) fn err_duplicate_tag_key() -> anyhow::Error {
    errorf("Duplicate Tag Keys are not allowed".to_string())
}

/// And - a tag to combine a prefix and multiple tags for lifecycle configuration rule.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct And {
    #[serde(rename = "XMLName")]
    pub xml_name: XmlName,             // `xml:"And"`
    #[serde(rename = "ObjectSizeGreaterThan")]
    pub object_size_greater_than: i64,    // `xml:"ObjectSizeGreaterThan,omitempty"`
    #[serde(rename = "ObjectSizeLessThan")]
    pub object_size_less_than: i64,       // `xml:"ObjectSizeLessThan,omitempty"`
    #[serde(rename = "Prefix")]
    pub prefix: Prefix,                // `xml:"Prefix,omitempty"`
    #[serde(rename = "Tags")]
    pub tags: Vec<Tag>,                // `xml:"Tag,omitempty"`
}

impl XmlUnmarshaler for And {
    /// default (reflection based) decoding of And
    fn unmarshal_xml(&mut self, decoder: &mut XmlDecoder, start: &XmlStartElement) -> Result<()> {
        self.xml_name = start.name.clone();
        while let Some(se) = decoder.next_start() {
            match se.name.local.as_str() {
                "ObjectSizeGreaterThan" => decoder.decode_element(&mut self.object_size_greater_than, &se)?,
                "ObjectSizeLessThan" => decoder.decode_element(&mut self.object_size_less_than, &se)?,
                "Prefix" => self.prefix = Prefix::of(decoder.element_text()),
                "Tag" => {
                    let mut tag = Tag::default();
                    decoder.decode_element(&mut tag, &se)?;
                    self.tags.push(tag);
                }
                _ => decoder.skip(),
            }
        }
        Ok(())
    }
}

impl XmlMarshaler for And {
    /// default (reflection based) encoding of And
    fn marshal_xml(&self, encoder: &mut XmlEncoder, start: XmlStartElement) {
        encoder.encode_start(&start);
        if self.object_size_greater_than != 0 {
            encoder.encode_element(&self.object_size_greater_than, xml_start("ObjectSizeGreaterThan"));
        }
        if self.object_size_less_than != 0 {
            encoder.encode_element(&self.object_size_less_than, xml_start("ObjectSizeLessThan"));
        }
        encoder.encode_element(&self.prefix, xml_start("Prefix"));
        for tag in &self.tags {
            encoder.encode_element(tag, xml_start("Tag"));
        }
        encoder.encode_end(&start.name)
    }
}

impl And {
    /// isEmpty returns true if Tags field is null
    pub fn is_empty(&self) -> bool {
        self.tags.len() == 0 && !self.prefix.set && self.object_size_greater_than == 0 && self.object_size_less_than == 0
    }

    /// Validate - validates the And field
    pub fn ensure_valid(&self) -> Result<()> {
        // > This is used in a Lifecycle Rule Filter to apply a logical AND to two or more predicates.
        // ref: https://docs.aws.amazon.com/AmazonS3/latest/API/API_LifecycleRuleAndOperator.html
        // i.e, predCount >= 2
        let mut pred_count: usize = 0;
        if self.prefix.set {
            pred_count += 1;
        }
        pred_count += self.tags.len();
        if self.object_size_greater_than > 0 {
            pred_count += 1;
        }
        if self.object_size_less_than > 0 {
            pred_count += 1;
        }

        if pred_count < 2 {
            return Err(err_xml_not_well_formed());
        }

        if self.contains_duplicate_tag() {
            return Err(err_duplicate_tag_key());
        }
        for tag in &self.tags {
            tag.ensure_valid()?;
        }

        if self.object_size_greater_than < 0 || self.object_size_less_than < 0 {
            return Err(err_xml_not_well_formed());
        }
        Ok(())
    }

    /// ContainsDuplicateTag - returns true if duplicate keys are present in And
    pub(crate) fn contains_duplicate_tag(&self) -> bool {
        let mut x: HashSet<String> = HashSet::with_capacity(self.tags.len());

        for tag in &self.tags {
            if x.contains(&tag.key) {
                return true;
            }
            x.insert(tag.key.clone());
        }

        false
    }

    /// BySize returns true when sz satisfies a
    /// ObjectSizeLessThan/ObjectSizeGreaterthan or a logical AND of these predicates
    /// Note: And combines size and other predicates like Tags, Prefix, etc. This
    /// method applies exclusively to size predicates only.
    pub(crate) fn by_size(&self, size: i64) -> bool {
        if self.object_size_greater_than > 0 && size <= self.object_size_greater_than {
            return false;
        }
        if self.object_size_less_than > 0 && size >= self.object_size_less_than {
            return false;
        }
        true
    }
}

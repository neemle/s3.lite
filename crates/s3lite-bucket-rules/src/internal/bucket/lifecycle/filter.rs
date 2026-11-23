//! PORT OF go-src/internal/bucket/lifecycle/filter.go (270 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::internal::bucket::lifecycle::{and, tag};
use crate::internal::bucket::lifecycle::and::And;
use crate::internal::bucket::lifecycle::error::{
    XmlDecoder, XmlEncoder, XmlMarshaler, XmlName, XmlStartElement, XmlUnmarshaler, errorf,
    xml_start,
};
use crate::internal::bucket::lifecycle::lifecycle::err_xml_not_well_formed;
use crate::internal::bucket::lifecycle::prefix::Prefix;
use crate::internal::bucket::lifecycle::tag::{Tag, err_unknown_xml_tag};
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

// "s3client/pkg/tags"
// TODO(port): S3 client tags.ParseObjectTags - approximated with url form decoding below.
fn tags_parse_object_tags(text: &str) -> HashMap<String, String> {
    url::form_urlencoded::parse(text.as_bytes()).map(|(key, value)| (key.into_owned(), value.into_owned())).collect()
}

/// The predicates a lifecycle Filter can carry; exactly one may be specified.
#[derive(Clone, Copy)]
enum Predicate {
    And,
    Prefix,
    Tag,
    SizeGreaterThan,
    SizeLessThan,
}

pub(crate) fn err_invalid_filter() -> anyhow::Error {
    errorf("Filter must have exactly one of Prefix, Tag, or And specified".to_string())
}

/// Filter - a filter for a lifecycle configuration Rule.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Filter {
    #[serde(rename = "XMLName")]
    pub xml_name: XmlName, // `xml:"Filter"`
    pub set: bool,

    #[serde(rename = "Prefix")]
    pub prefix: Prefix,

    #[serde(rename = "ObjectSizeGreaterThan")]
    pub object_size_greater_than: i64, // `xml:"ObjectSizeGreaterThan,omitempty"`
    #[serde(rename = "ObjectSizeLessThan")]
    pub object_size_less_than: i64,    // `xml:"ObjectSizeLessThan,omitempty"`

    #[serde(rename = "And")]
    pub and: And,
    #[serde(rename = "andSet")]
    pub and_set: bool,

    #[serde(rename = "Tag")]
    pub tag: Tag,
    #[serde(rename = "tagSet")]
    pub tag_set: bool,

    // Caching tags, only once
    #[serde(rename = "cachedTags")]
    pub cached_tags: Option<HashMap<String, String>>,
}

impl XmlMarshaler for Filter {
    /// MarshalXML - produces the xml representation of the Filter struct
    /// only one of Prefix, And and Tag should be present in the output.
    fn marshal_xml(&self, encoder: &mut XmlEncoder, start: XmlStartElement) {
        let f = self;
        if !f.set {
            return;
        }

        encoder.encode_start(&start);

        if !f.and.is_empty() {
            encoder.encode_element(&f.and, xml_start("And"));
        } else if !f.tag.is_blank() {
            encoder.encode_element(&f.tag, xml_start("Tag"));
        } else {
            // Always print Prefix field when both And & Tag are empty
            encoder.encode_element(&f.prefix, xml_start("Prefix"));

            if f.object_size_less_than > 0 {
                encoder.encode_element(&f.object_size_less_than, xml_start("ObjectSizeLessThan"));
            }
            if f.object_size_greater_than > 0 {
                encoder.encode_element(&f.object_size_greater_than, xml_start("ObjectSizeGreaterThan"));
            }
        }

        encoder.encode_end(&start.name)
    }
}

impl XmlUnmarshaler for Filter {
    /// UnmarshalXML - decodes XML data.
    fn unmarshal_xml(&mut self, decoder: &mut XmlDecoder, _start: &XmlStartElement) -> Result<()> {
        self.set = true;
        while let Some(se) = decoder.next_start() {
            self.decode_child(decoder, &se)?;
        }
        Ok(())
    }
}

impl Filter {
    /// Decodes the child element `se` into the matching predicate of the filter.
    fn decode_child(&mut self, decoder: &mut XmlDecoder, se: &XmlStartElement) -> Result<()> {
        match se.name.local.as_str() {
            "Prefix" => {
                self.prefix = Prefix::of(decoder.element_text());
            }
            "And" => {
                let mut and = And::default();
                decoder.decode_element(&mut and, se)?;
                self.and = and;
                self.and_set = true;
            }
            "Tag" => {
                let mut tag = Tag::default();
                decoder.decode_element(&mut tag, se)?;
                self.tag = tag;
                self.tag_set = true;
            }
            "ObjectSizeLessThan" => self.object_size_less_than = decode_size(decoder, se)?,
            "ObjectSizeGreaterThan" => self.object_size_greater_than = decode_size(decoder, se)?,
            _ => return Err(err_unknown_xml_tag()),
        }
        Ok(())
    }
}

fn decode_size(decoder: &mut XmlDecoder, se: &XmlStartElement) -> Result<i64> {
    let mut size: i64 = 0;
    decoder.decode_element(&mut size, se)?;
    Ok(size)
}

impl Filter {
    /// IsEmpty returns true if Filter is not specified in the XML
    pub fn is_blank(&self) -> bool {
        !self.set
    }

    /// Validate - validates the filter element
    pub fn ensure_valid(&self) -> Result<()> {
        if self.is_blank() {
            return Err(err_xml_not_well_formed());
        }
        // A Filter must have exactly one of Prefix, Tag,
        // ObjectSize{LessThan,GreaterThan} or And specified.
        // Note: S3 supports empty <Filter></Filter>, so having no predicate is
        // valid.
        let predicates = self.specified_predicates();
        if predicates.len() > 1 {
            return Err(err_invalid_filter());
        }
        match predicates.first() {
            Some(&predicate) => self.validate_predicate(predicate),
            None => Ok(()),
        }
    }

    fn specified_predicates(&self) -> Vec<Predicate> {
        [
            (!self.and.is_empty(), Predicate::And),
            (self.prefix.set, Predicate::Prefix),
            (!self.tag.is_blank(), Predicate::Tag),
            (self.object_size_greater_than != 0, Predicate::SizeGreaterThan),
            (self.object_size_less_than != 0, Predicate::SizeLessThan),
        ]
        .into_iter()
        .filter_map(|(specified, predicate)| specified.then_some(predicate))
        .collect()
    }

    fn validate_predicate(&self, predicate: Predicate) -> Result<()> {
        match predicate {
            Predicate::Prefix => Ok(()),
            Predicate::And => self.and.ensure_valid(),
            Predicate::Tag => self.tag.ensure_valid(),
            Predicate::SizeLessThan if self.object_size_less_than < 0 => Err(err_xml_not_well_formed()),
            Predicate::SizeGreaterThan if self.object_size_greater_than < 0 => Err(err_xml_not_well_formed()),
            Predicate::SizeLessThan | Predicate::SizeGreaterThan => Ok(()),
        }
    }

    /// The tags an object has to carry to satisfy the filter.
    // NB: Go's value receiver never persisted cachedTags either; the cache is rebuilt locally.
    fn required_tags(&self) -> HashMap<String, String> {
        if let Some(cached) = &self.cached_tags {
            return cached.clone();
        }
        let mut cache: HashMap<String, String> = HashMap::new();
        for tag in self.and.tags.iter().chain(std::iter::once(&self.tag)) {
            if !tag.is_blank() {
                cache.insert(tag.key.clone(), tag.value.clone());
            }
        }
        cache
    }

    /// TestTags tests if the object tags satisfy the Filter tags requirement,
    /// it returns true if there is no tags in the underlying Filter.
    pub(crate) fn test_tags(&self, user_tags: &str) -> bool {
        let cached_tags = self.required_tags();

        // This filter does not have any tags, always return true
        if cached_tags.is_empty() {
            return true;
        }

        let tags_map = tags_parse_object_tags(user_tags);

        // Not enough tags on object to satisfy the rule filter's tags
        if tags_map.len() < cached_tags.len() {
            return false;
        }

        cached_tags.iter().all(|(k, cv)| tags_map.get(k) == Some(cv))
    }

    /// BySize returns true if sz satisfies one of ObjectSizeGreaterThan,
    /// ObjectSizeLessThan predicates or a combination of them via And.
    pub(crate) fn by_size(&self, size: i64) -> bool {
        let f = self;
        if f.object_size_greater_than > 0 && size <= f.object_size_greater_than {
            return false;
        }
        if f.object_size_less_than > 0 && size >= f.object_size_less_than {
            return false;
        }
        if !f.and.is_empty() {
            return f.and.by_size(size);
        }
        true
    }
}

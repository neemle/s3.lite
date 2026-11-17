//! PORT OF go-src/internal/bucket/lifecycle/filter.go (270 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

// "s3client/pkg/tags"
// TODO(port): S3 client tags.ParseObjectTags - approximated with url form decoding below.
fn tags_ParseObjectTags(s: &str) -> Result<HashMap<String, String>> {
    let mut m = HashMap::new();
    if s == "" {
        return Ok(m);
    }
    for (k, v) in url::form_urlencoded::parse(s.as_bytes()) {
        m.insert(k.into_owned(), v.into_owned());
    }
    Ok(m)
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

pub fn errInvalidFilter() -> anyhow::Error {
    Errorf("Filter must have exactly one of Prefix, Tag, or And specified".to_string())
}

/// Filter - a filter for a lifecycle configuration Rule.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Filter {
    pub XMLName: xml_Name, // `xml:"Filter"`
    pub set: bool,

    pub Prefix: Prefix,

    pub ObjectSizeGreaterThan: i64, // `xml:"ObjectSizeGreaterThan,omitempty"`
    pub ObjectSizeLessThan: i64,    // `xml:"ObjectSizeLessThan,omitempty"`

    pub And: And,
    pub andSet: bool,

    pub Tag: Tag,
    pub tagSet: bool,

    // Caching tags, only once
    pub cachedTags: Option<HashMap<String, String>>,
}

impl xml_Marshaler for Filter {
    /// MarshalXML - produces the xml representation of the Filter struct
    /// only one of Prefix, And and Tag should be present in the output.
    fn MarshalXML(&self, e: &mut xml_Encoder, start: xml_StartElement) -> Result<()> {
        let f = self;
        if !f.set {
            return Ok(());
        }

        e.EncodeStart(&start)?;

        if !f.And.isEmpty() {
            e.EncodeElement(&f.And, xml_Start("And"))?;
        } else if !f.Tag.IsEmpty() {
            e.EncodeElement(&f.Tag, xml_Start("Tag"))?;
        } else {
            // Always print Prefix field when both And & Tag are empty
            e.EncodeElement(&f.Prefix, xml_Start("Prefix"))?;

            if f.ObjectSizeLessThan > 0 {
                e.EncodeElement(&f.ObjectSizeLessThan, xml_Start("ObjectSizeLessThan"))?;
            }
            if f.ObjectSizeGreaterThan > 0 {
                e.EncodeElement(&f.ObjectSizeGreaterThan, xml_Start("ObjectSizeGreaterThan"))?;
            }
        }

        e.EncodeEnd(&start.Name)
    }
}

impl xml_Unmarshaler for Filter {
    /// UnmarshalXML - decodes XML data.
    fn UnmarshalXML(&mut self, d: &mut xml_Decoder, start: &xml_StartElement) -> Result<()> {
        self.set = true;
        while let Some(se) = d.NextStart()? {
            self.decodeChild(d, &se)?;
        }
        Ok(())
    }
}

impl Filter {
    /// Decodes the child element `se` into the matching predicate of the filter.
    fn decodeChild(&mut self, d: &mut xml_Decoder, se: &xml_StartElement) -> Result<()> {
        match se.Name.Local.as_str() {
            "Prefix" => {
                let mut p = Prefix::default();
                d.DecodeElement(&mut p, se)?;
                self.Prefix = p;
            }
            "And" => {
                let mut and = And::default();
                d.DecodeElement(&mut and, se)?;
                self.And = and;
                self.andSet = true;
            }
            "Tag" => {
                let mut tag = Tag::default();
                d.DecodeElement(&mut tag, se)?;
                self.Tag = tag;
                self.tagSet = true;
            }
            "ObjectSizeLessThan" => self.ObjectSizeLessThan = decodeSize(d, se)?,
            "ObjectSizeGreaterThan" => self.ObjectSizeGreaterThan = decodeSize(d, se)?,
            _ => return Err(errUnknownXMLTag()),
        }
        Ok(())
    }
}

fn decodeSize(d: &mut xml_Decoder, se: &xml_StartElement) -> Result<i64> {
    let mut sz: i64 = 0;
    d.DecodeElement(&mut sz, se)?;
    Ok(sz)
}

impl Filter {
    /// IsEmpty returns true if Filter is not specified in the XML
    pub fn IsEmpty(&self) -> bool {
        !self.set
    }

    /// Validate - validates the filter element
    pub fn Validate(&self) -> Result<()> {
        if self.IsEmpty() {
            return Err(errXMLNotWellFormed());
        }
        // A Filter must have exactly one of Prefix, Tag,
        // ObjectSize{LessThan,GreaterThan} or And specified.
        // Note: S3 supports empty <Filter></Filter>, so having no predicate is
        // valid.
        let predicates = self.specifiedPredicates();
        if predicates.len() > 1 {
            return Err(errInvalidFilter());
        }
        match predicates.first() {
            Some(&predicate) => self.validatePredicate(predicate),
            None => Ok(()),
        }
    }

    fn specifiedPredicates(&self) -> Vec<Predicate> {
        [
            (!self.And.isEmpty(), Predicate::And),
            (self.Prefix.set, Predicate::Prefix),
            (!self.Tag.IsEmpty(), Predicate::Tag),
            (self.ObjectSizeGreaterThan != 0, Predicate::SizeGreaterThan),
            (self.ObjectSizeLessThan != 0, Predicate::SizeLessThan),
        ]
        .into_iter()
        .filter_map(|(specified, predicate)| specified.then_some(predicate))
        .collect()
    }

    fn validatePredicate(&self, predicate: Predicate) -> Result<()> {
        match predicate {
            Predicate::Prefix => Ok(()),
            Predicate::And => self.And.Validate(),
            Predicate::Tag => self.Tag.Validate(),
            Predicate::SizeLessThan if self.ObjectSizeLessThan < 0 => Err(errXMLNotWellFormed()),
            Predicate::SizeGreaterThan if self.ObjectSizeGreaterThan < 0 => Err(errXMLNotWellFormed()),
            Predicate::SizeLessThan | Predicate::SizeGreaterThan => Ok(()),
        }
    }

    /// The tags an object has to carry to satisfy the filter.
    // NB: Go's value receiver never persisted cachedTags either; the cache is rebuilt locally.
    fn requiredTags(&self) -> HashMap<String, String> {
        if let Some(cached) = &self.cachedTags {
            return cached.clone();
        }
        let mut cache: HashMap<String, String> = HashMap::new();
        for t in self.And.Tags.iter().chain(std::iter::once(&self.Tag)) {
            if !t.IsEmpty() {
                cache.insert(t.Key.clone(), t.Value.clone());
            }
        }
        cache
    }

    /// TestTags tests if the object tags satisfy the Filter tags requirement,
    /// it returns true if there is no tags in the underlying Filter.
    pub fn TestTags(&self, userTags: &str) -> bool {
        let cachedTags = self.requiredTags();

        // This filter does not have any tags, always return true
        if cachedTags.is_empty() {
            return true;
        }

        let Ok(tagsMap) = tags_ParseObjectTags(userTags) else {
            return false;
        };

        // Not enough tags on object to satisfy the rule filter's tags
        if tagsMap.len() < cachedTags.len() {
            return false;
        }

        cachedTags.iter().all(|(k, cv)| tagsMap.get(k) == Some(cv))
    }

    /// BySize returns true if sz satisfies one of ObjectSizeGreaterThan,
    /// ObjectSizeLessThan predicates or a combination of them via And.
    pub fn BySize(&self, sz: i64) -> bool {
        let f = self;
        if f.ObjectSizeGreaterThan > 0 && sz <= f.ObjectSizeGreaterThan {
            return false;
        }
        if f.ObjectSizeLessThan > 0 && sz >= f.ObjectSizeLessThan {
            return false;
        }
        if !f.And.isEmpty() {
            return f.And.BySize(sz);
        }
        true
    }
}

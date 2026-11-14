//! PORT OF go-src/internal/bucket/lifecycle/filter.go (270 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of MinIO Object Storage stack
// (GNU AGPLv3, see original source header)

// "github.com/minio/minio-go/v7/pkg/tags"
// TODO(port): minio-go tags.ParseObjectTags - approximated with url form decoding below.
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
        let f = self;
        f.set = true;
        loop {
            // Read tokens from the XML document in a stream.
            let t = match d.Token() {
                Ok(t) => t,
                Err(err) => {
                    if xml_IsEOF(&err) {
                        break;
                    }
                    return Err(err);
                }
            };

            if let xml_Token::StartElement(se) = t {
                match se.Name.Local.as_str() {
                    "Prefix" => {
                        let mut p = Prefix::default();
                        d.DecodeElement(&mut p, &se)?;
                        f.Prefix = p;
                    }
                    "And" => {
                        let mut and = And::default();
                        d.DecodeElement(&mut and, &se)?;
                        f.And = and;
                        f.andSet = true;
                    }
                    "Tag" => {
                        let mut tag = Tag::default();
                        d.DecodeElement(&mut tag, &se)?;
                        f.Tag = tag;
                        f.tagSet = true;
                    }
                    "ObjectSizeLessThan" => {
                        let mut sz: i64 = 0;
                        d.DecodeElement(&mut sz, &se)?;
                        f.ObjectSizeLessThan = sz;
                    }
                    "ObjectSizeGreaterThan" => {
                        let mut sz: i64 = 0;
                        d.DecodeElement(&mut sz, &se)?;
                        f.ObjectSizeGreaterThan = sz;
                    }
                    _ => {
                        return Err(errUnknownXMLTag());
                    }
                }
            }
        }
        Ok(())
    }
}

impl Filter {
    /// IsEmpty returns true if Filter is not specified in the XML
    pub fn IsEmpty(&self) -> bool {
        !self.set
    }

    /// Validate - validates the filter element
    pub fn Validate(&self) -> Result<()> {
        let f = self;
        if f.IsEmpty() {
            return Err(errXMLNotWellFormed());
        }
        // A Filter must have exactly one of Prefix, Tag,
        // ObjectSize{LessThan,GreaterThan} or And specified.
        #[derive(PartialEq, Eq, Clone, Copy)]
        enum predType {
            nonePred,
            prefixPred,
            andPred,
            tagPred,
            sizeLtPred,
            sizeGtPred,
        }
        let mut predCount: usize = 0;
        let mut pType = predType::nonePred;
        if !f.And.isEmpty() {
            pType = predType::andPred;
            predCount += 1;
        }
        if f.Prefix.set {
            pType = predType::prefixPred;
            predCount += 1;
        }
        if !f.Tag.IsEmpty() {
            pType = predType::tagPred;
            predCount += 1;
        }
        if f.ObjectSizeGreaterThan != 0 {
            pType = predType::sizeGtPred;
            predCount += 1;
        }
        if f.ObjectSizeLessThan != 0 {
            pType = predType::sizeLtPred;
            predCount += 1;
        }
        // Note: S3 supports empty <Filter></Filter>, so predCount == 0 is
        // valid.
        if predCount > 1 {
            return Err(errInvalidFilter());
        }

        let mut err: Result<()> = Ok(());
        match pType {
            predType::nonePred => {
                // S3 supports empty <Filter></Filter>
            }
            predType::prefixPred => {}
            predType::andPred => {
                err = f.And.Validate();
            }
            predType::tagPred => {
                err = f.Tag.Validate();
            }
            predType::sizeLtPred => {
                if f.ObjectSizeLessThan < 0 {
                    err = Err(errXMLNotWellFormed());
                }
            }
            predType::sizeGtPred => {
                if f.ObjectSizeGreaterThan < 0 {
                    err = Err(errXMLNotWellFormed());
                }
            }
        }
        err
    }

    /// TestTags tests if the object tags satisfy the Filter tags requirement,
    /// it returns true if there is no tags in the underlying Filter.
    // NB: Go's value receiver never persisted cachedTags either; the cache is rebuilt locally.
    pub fn TestTags(&self, userTags: &str) -> bool {
        let f = self;
        let cachedTags: HashMap<String, String> = match &f.cachedTags {
            Some(c) => c.clone(),
            None => {
                let mut cache: HashMap<String, String> = HashMap::new();
                let mut all: Vec<&Tag> = f.And.Tags.iter().collect();
                all.push(&f.Tag);
                for t in all {
                    if !t.IsEmpty() {
                        cache.insert(t.Key.clone(), t.Value.clone());
                    }
                }
                cache
            }
        };

        // This filter does not have any tags, always return true
        if cachedTags.len() == 0 {
            return true;
        }

        let tagsMap = match tags_ParseObjectTags(userTags) {
            Ok(m) => m,
            Err(_) => return false,
        };

        // Not enough tags on object to satisfy the rule filter's tags
        if tagsMap.len() < cachedTags.len() {
            return false;
        }

        let mut mismatch = false;
        for (k, cv) in &cachedTags {
            match tagsMap.get(k) {
                Some(v) if v == cv => {}
                _ => {
                    mismatch = true;
                    break;
                }
            }
        }
        !mismatch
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

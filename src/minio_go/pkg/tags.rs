//! github.com/minio/minio-go/v7/pkg/tags -- object/bucket tagging.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

// Error contains tag specific error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    code: String,
    message: String,
}

impl Error {
    pub fn new(code: &str, message: &str) -> Error {
        Error { code: code.to_string(), message: message.to_string() }
    }

    // Code contains error code.
    pub fn Code(&self) -> String {
        self.code.clone()
    }

    // Error contains error message.
    pub fn Error(&self) -> String {
        self.message.clone()
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}
impl std::error::Error for Error {}

pub fn ErrTooManyObjectTags() -> Error {
    Error::new("BadRequest", "Tags cannot be more than 10")
}
pub fn ErrTooManyTags() -> Error {
    Error::new("BadRequest", "Tags cannot be more than 50")
}
pub fn ErrInvalidTagKey() -> Error {
    Error::new("InvalidTag", "The TagKey you have provided is invalid")
}
pub fn ErrInvalidTagValue() -> Error {
    Error::new("InvalidTag", "The TagValue you have provided is invalid")
}
pub fn ErrInvalidTagKeyUnique() -> Error {
    Error::new("InvalidTag", "Cannot provide multiple Tags with the same key")
}

const maxKeyLength: usize = 128;
const maxValueLength: usize = 256;
const maxObjectTagCount: usize = 10;
const maxTagCount: usize = 50;

fn validTagKeyValue(s: &str) -> bool {
    // ^[a-zA-Z0-9-+\-._:/@ ]+$ (empty handled by callers)
    s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '+' | '.' | '_' | ':' | '/' | '@' | ' ' | '='))
}

fn checkKey(key: &str) -> std::result::Result<(), Error> {
    if key.chars().count() == 0 || key.chars().count() > maxKeyLength || !validTagKeyValue(key) {
        return Err(ErrInvalidTagKey());
    }
    Ok(())
}

fn checkValue(value: &str) -> std::result::Result<(), Error> {
    if value != "" {
        if value.chars().count() > maxValueLength || !validTagKeyValue(value) {
            return Err(ErrInvalidTagValue());
        }
    }
    Ok(())
}

// Tag denotes key and value.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tag {
    #[serde(rename = "Key", default)]
    pub Key: String,
    #[serde(rename = "Value", default)]
    pub Value: String,
}

impl Tag {
    pub fn IsEmpty(&self) -> bool {
        self.Key == ""
    }

    pub fn Validate(&self) -> std::result::Result<(), Error> {
        checkKey(&self.Key)?;
        checkValue(&self.Value)
    }
}

impl std::fmt::Display for Tag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}={}", self.Key, self.Value)
    }
}

// tagSet represents list of unique tags (the XML <TagSet>).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct tagSet {
    #[serde(rename = "Tag", default)]
    pub Tags: Vec<Tag>,
    #[serde(skip)]
    pub isObject: bool,
}

impl tagSet {
    pub fn remove(&mut self, key: &str) {
        self.Tags.retain(|t| t.Key != key);
    }

    pub fn set(&mut self, key: &str, value: &str, failOnExist: bool) -> std::result::Result<(), Error> {
        if failOnExist && self.Tags.iter().any(|t| t.Key == key) {
            return Err(ErrInvalidTagKeyUnique());
        }
        checkKey(key)?;
        checkValue(value)?;
        let limit = if self.isObject { maxObjectTagCount } else { maxTagCount };
        let exists = self.Tags.iter().any(|t| t.Key == key);
        if !exists && self.Tags.len() >= limit {
            return Err(if self.isObject { ErrTooManyObjectTags() } else { ErrTooManyTags() });
        }
        if let Some(t) = self.Tags.iter_mut().find(|t| t.Key == key) {
            t.Value = value.to_string();
        } else {
            self.Tags.push(Tag { Key: key.to_string(), Value: value.to_string() });
        }
        Ok(())
    }

    pub fn count(&self) -> usize {
        self.Tags.len()
    }

    pub fn toMap(&self) -> HashMap<String, String> {
        self.Tags.iter().map(|t| (t.Key.clone(), t.Value.clone())).collect()
    }
}

// Tags is list of tags of XML request/response as per
// https://docs.aws.amazon.com/AmazonS3/latest/API/API_GetBucketTagging.html#API_GetBucketTagging_RequestBody
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "Tagging")]
pub struct Tags {
    #[serde(rename = "TagSet", default)]
    pub TagSet: tagSet,
}

impl Tags {
    // String returns tags in query string format (sorted by key).
    pub fn String(&self) -> String {
        self.ToQuery()
    }

    // ToQuery returns tags in query string format.
    pub fn ToQuery(&self) -> String {
        let mut pairs: Vec<(&String, &String)> = self.TagSet.Tags.iter().map(|t| (&t.Key, &t.Value)).collect();
        pairs.sort();
        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        for (k, v) in pairs {
            ser.append_pair(k, v);
        }
        ser.finish()
    }

    // Count - return number of tags accounted for
    pub fn Count(&self) -> usize {
        self.TagSet.count()
    }

    // ToMap returns copy of tags.
    pub fn ToMap(&self) -> HashMap<String, String> {
        self.TagSet.toMap()
    }

    // Map is an alias of ToMap.
    pub fn Map(&self) -> HashMap<String, String> {
        self.TagSet.toMap()
    }

    // ContainsKey - checks if the key is present.
    pub fn ContainsKey(&self, key: &str) -> bool {
        self.TagSet.Tags.iter().any(|t| t.Key == key)
    }

    // Set sets a tag.
    pub fn Set(&mut self, key: &str, value: &str) -> std::result::Result<(), Error> {
        self.TagSet.set(key, value, false)
    }

    // Remove removes a tag.
    pub fn Remove(&mut self, key: &str) {
        self.TagSet.remove(key)
    }

    pub fn IsEmpty(&self) -> bool {
        self.TagSet.Tags.is_empty()
    }

    // MarshalXML encodes to XML (root element Tagging).
    pub fn MarshalXML(&self) -> Result<Vec<u8>> {
        Ok(quick_xml::se::to_string(self)?.into_bytes())
    }

    fn validate(&self) -> std::result::Result<(), Error> {
        let limit = if self.TagSet.isObject { maxObjectTagCount } else { maxTagCount };
        if self.TagSet.Tags.len() > limit {
            return Err(if self.TagSet.isObject { ErrTooManyObjectTags() } else { ErrTooManyTags() });
        }
        let mut seen: HashSet<&str> = HashSet::new();
        for t in self.TagSet.Tags.iter() {
            t.Validate()?;
            if !seen.insert(t.Key.as_str()) {
                return Err(ErrInvalidTagKeyUnique());
            }
        }
        Ok(())
    }
}

impl std::fmt::Display for Tags {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.ToQuery())
    }
}

fn parseXML<R: std::io::Read>(mut reader: R, isObject: bool) -> Result<Tags> {
    let mut buf = Vec::new();
    reader.read_to_end(&mut buf)?;
    let s = String::from_utf8(buf)?;
    let mut tags: Tags = quick_xml::de::from_str(&s)?;
    tags.TagSet.isObject = isObject;
    tags.validate()?;
    Ok(tags)
}

// ParseBucketXML decodes XML data of tags in reader specified in
// https://docs.aws.amazon.com/AmazonS3/latest/API/API_PutBucketTagging.html#API_PutBucketTagging_RequestSyntax.
pub fn ParseBucketXML<R: std::io::Read>(reader: R) -> Result<Tags> {
    parseXML(reader, false)
}

// ParseObjectXML decodes XML data of tags in reader specified in
// https://docs.aws.amazon.com/AmazonS3/latest/API/API_PutObjectTagging.html#API_PutObjectTagging_RequestSyntax
pub fn ParseObjectXML<R: std::io::Read>(reader: R) -> Result<Tags> {
    parseXML(reader, true)
}

fn NewTagsInternal(tagMap: &HashMap<String, String>, isObject: bool) -> Result<Tags> {
    let mut ts = tagSet { Tags: Vec::new(), isObject };
    // Deterministic order: sorted by key.
    let mut keys: Vec<&String> = tagMap.keys().collect();
    keys.sort();
    for k in keys {
        ts.set(k, &tagMap[k], true).map_err(anyhow::Error::new)?;
    }
    let t = Tags { TagSet: ts };
    t.validate()?;
    Ok(t)
}

// NewTags creates Tags from tagMap, If isObject is set, it validates for object tags.
pub fn NewTags(tagMap: &HashMap<String, String>, isObject: bool) -> Result<Tags> {
    NewTagsInternal(tagMap, isObject)
}

// MapToObjectTags converts an input map of key and value into
// *Tags data structure with validation.
pub fn MapToObjectTags(tagMap: &HashMap<String, String>) -> Result<Tags> {
    NewTagsInternal(tagMap, true)
}

// MapToBucketTags converts an input map of key and value into
// *Tags data structure with validation.
pub fn MapToBucketTags(tagMap: &HashMap<String, String>) -> Result<Tags> {
    NewTagsInternal(tagMap, false)
}

fn parseQuery(s: &str) -> Result<HashMap<String, String>> {
    let mut m: HashMap<String, String> = HashMap::new();
    for (k, v) in url::form_urlencoded::parse(s.as_bytes()) {
        let k = k.into_owned();
        if m.contains_key(&k) {
            return Err(anyhow::Error::new(ErrInvalidTagKeyUnique()));
        }
        m.insert(k, v.into_owned());
    }
    Ok(m)
}

// Parse decodes HTTP query formatted string into tags which is limited by isObject.
// A query formatted string is like "key1=value1&key2=value2".
pub fn Parse(s: &str, isObject: bool) -> Result<Tags> {
    let m = parseQuery(s)?;
    NewTagsInternal(&m, isObject)
}

// ParseObjectTags decodes HTTP query formatted string into tags. A query formatted string is like "key1=value1&key2=value2".
pub fn ParseObjectTags(s: &str) -> Result<Tags> {
    Parse(s, true)
}

// ParseBucketTags decodes HTTP query formatted string into bucket tags.
pub fn ParseBucketTags(s: &str) -> Result<Tags> {
    Parse(s, false)
}

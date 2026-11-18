//! s3client/pkg/tags -- object/bucket tagging.
#![warn(unused_must_use)]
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
    pub fn code(&self) -> String {
        self.code.clone()
    }

    // Error contains error message.
    pub fn error(&self) -> String {
        self.message.clone()
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}
impl std::error::Error for Error {}

pub fn err_too_many_object_tags() -> Error {
    Error::new("BadRequest", "Tags cannot be more than 10")
}
pub fn err_too_many_tags() -> Error {
    Error::new("BadRequest", "Tags cannot be more than 50")
}
pub fn err_invalid_tag_key() -> Error {
    Error::new("InvalidTag", "The TagKey you have provided is invalid")
}
pub fn err_invalid_tag_value() -> Error {
    Error::new("InvalidTag", "The TagValue you have provided is invalid")
}
pub fn err_invalid_tag_key_unique() -> Error {
    Error::new("InvalidTag", "Cannot provide multiple Tags with the same key")
}

const MAX_KEY_LENGTH: usize = 128;
const MAX_VALUE_LENGTH: usize = 256;
const MAX_OBJECT_TAG_COUNT: usize = 10;
const MAX_TAG_COUNT: usize = 50;

fn valid_tag_key_value(text: &str) -> bool {
    // ^[a-zA-Z0-9-+\-._:/@ ]+$ (empty handled by callers)
    text.chars().all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '+' | '.' | '_' | ':' | '/' | '@' | ' ' | '='))
}

fn check_key(key: &str) -> std::result::Result<(), Error> {
    if key.chars().count() == 0 || key.chars().count() > MAX_KEY_LENGTH || !valid_tag_key_value(key) {
        return Err(err_invalid_tag_key());
    }
    Ok(())
}

fn check_value(value: &str) -> std::result::Result<(), Error> {
    if value != ""
        && (value.chars().count() > MAX_VALUE_LENGTH || !valid_tag_key_value(value)) {
            return Err(err_invalid_tag_value());
        }
    Ok(())
}

// Tag denotes key and value.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tag {
    #[serde(rename = "Key", default)]
    pub key: String,
    #[serde(rename = "Value", default)]
    pub value: String,
}

impl Tag {
    pub fn is_blank(&self) -> bool {
        self.key == ""
    }

    pub fn ensure_valid(&self) -> std::result::Result<(), Error> {
        check_key(&self.key)?;
        check_value(&self.value)
    }
}

impl std::fmt::Display for Tag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}={}", self.key, self.value)
    }
}

// tagSet represents list of unique tags (the XML <TagSet>).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "tagSet")]
pub struct TagSet {
    #[serde(rename = "Tag", default)]
    pub tags: Vec<Tag>,
    #[serde(skip)]
    pub is_object: bool,
}

impl TagSet {
    pub fn remove(&mut self, key: &str) {
        self.tags.retain(|tag| tag.key != key);
    }

    pub fn set(&mut self, key: &str, value: &str, fail_on_exist: bool) -> std::result::Result<(), Error> {
        if fail_on_exist && self.tags.iter().any(|tag| tag.key == key) {
            return Err(err_invalid_tag_key_unique());
        }
        check_key(key)?;
        check_value(value)?;
        let limit = if self.is_object { MAX_OBJECT_TAG_COUNT } else { MAX_TAG_COUNT };
        let exists = self.tags.iter().any(|tag| tag.key == key);
        if !exists && self.tags.len() >= limit {
            return Err(if self.is_object { err_too_many_object_tags() } else { err_too_many_tags() });
        }
        if let Some(tag) = self.tags.iter_mut().find(|tag| tag.key == key) {
            tag.value = value.to_string();
        } else {
            self.tags.push(Tag { key: key.to_string(), value: value.to_string() });
        }
        Ok(())
    }

    pub fn count(&self) -> usize {
        self.tags.len()
    }

    pub fn to_map(&self) -> HashMap<String, String> {
        self.tags.iter().map(|tag| (tag.key.clone(), tag.value.clone())).collect()
    }
}

// Tags is list of tags of XML request/response as per
// https://docs.aws.amazon.com/AmazonS3/latest/API/API_GetBucketTagging.html#API_GetBucketTagging_RequestBody
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "Tagging")]
pub struct Tags {
    #[serde(rename = "TagSet", default)]
    pub tag_set: TagSet,
}

impl Tags {
    // String returns tags in query string format (sorted by key).
    pub fn string(&self) -> String {
        self.to_query()
    }

    // ToQuery returns tags in query string format.
    pub fn to_query(&self) -> String {
        let mut pairs: Vec<(&String, &String)> = self.tag_set.tags.iter().map(|tag| (&tag.key, &tag.value)).collect();
        pairs.sort();
        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        for (k, value) in pairs {
            ser.append_pair(k, value);
        }
        ser.finish()
    }

    // Count - return number of tags accounted for
    pub fn count(&self) -> usize {
        self.tag_set.count()
    }

    // ToMap returns copy of tags.
    pub fn to_map(&self) -> HashMap<String, String> {
        self.tag_set.to_map()
    }

    // Map is an alias of ToMap.
    pub fn map(&self) -> HashMap<String, String> {
        self.tag_set.to_map()
    }

    // ContainsKey - checks if the key is present.
    pub fn contains_key(&self, key: &str) -> bool {
        self.tag_set.tags.iter().any(|tag| tag.key == key)
    }

    // Set sets a tag.
    pub fn set(&mut self, key: &str, value: &str) -> std::result::Result<(), Error> {
        self.tag_set.set(key, value, false)
    }

    // Remove removes a tag.
    pub fn remove_entries(&mut self, key: &str) {
        self.tag_set.remove(key)
    }

    pub fn is_blank(&self) -> bool {
        self.tag_set.tags.is_empty()
    }

    // MarshalXML encodes to XML (root element Tagging).
    pub fn marshal_xml(&self) -> Result<Vec<u8>> {
        Ok(quick_xml::se::to_string(self)?.into_bytes())
    }

    pub fn validate(&self) -> std::result::Result<(), Error> {
        let limit = if self.tag_set.is_object { MAX_OBJECT_TAG_COUNT } else { MAX_TAG_COUNT };
        if self.tag_set.tags.len() > limit {
            return Err(if self.tag_set.is_object { err_too_many_object_tags() } else { err_too_many_tags() });
        }
        let mut seen: HashSet<&str> = HashSet::new();
        for tag in self.tag_set.tags.iter() {
            tag.ensure_valid()?;
            if !seen.insert(tag.key.as_str()) {
                return Err(err_invalid_tag_key_unique());
            }
        }
        Ok(())
    }
}

impl std::fmt::Display for Tags {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.to_query())
    }
}

fn parse_xml<R: std::io::Read>(mut reader: R, is_object: bool) -> Result<Tags> {
    let mut buffer = Vec::new();
    reader.read_to_end(&mut buffer)?;
    let text = String::from_utf8(buffer)?;
    let mut tags: Tags = quick_xml::de::from_str(&text)?;
    tags.tag_set.is_object = is_object;
    tags.validate()?;
    Ok(tags)
}

// ParseBucketXML decodes XML data of tags in reader specified in
// https://docs.aws.amazon.com/AmazonS3/latest/API/API_PutBucketTagging.html#API_PutBucketTagging_RequestSyntax.
pub fn parse_bucket_xml<R: std::io::Read>(reader: R) -> Result<Tags> {
    parse_xml(reader, false)
}

// ParseObjectXML decodes XML data of tags in reader specified in
// https://docs.aws.amazon.com/AmazonS3/latest/API/API_PutObjectTagging.html#API_PutObjectTagging_RequestSyntax
pub fn parse_object_xml<R: std::io::Read>(reader: R) -> Result<Tags> {
    parse_xml(reader, true)
}

fn new_tags_internal(tag_map: &HashMap<String, String>, is_object: bool) -> Result<Tags> {
    let mut ts = TagSet { tags: Vec::new(), is_object };
    // Deterministic order: sorted by key.
    let mut keys: Vec<&String> = tag_map.keys().collect();
    keys.sort();
    for k in keys {
        ts.set(k, &tag_map[k], true).map_err(anyhow::Error::new)?;
    }
    let tags = Tags { tag_set: ts };
    tags.validate()?;
    Ok(tags)
}

// NewTags creates Tags from tagMap, If isObject is set, it validates for object tags.
pub fn new_tags(tag_map: &HashMap<String, String>, is_object: bool) -> Result<Tags> {
    new_tags_internal(tag_map, is_object)
}

// MapToObjectTags converts an input map of key and value into
// *Tags data structure with validation.
pub fn map_to_object_tags(tag_map: &HashMap<String, String>) -> Result<Tags> {
    new_tags_internal(tag_map, true)
}

// MapToBucketTags converts an input map of key and value into
// *Tags data structure with validation.
pub fn map_to_bucket_tags(tag_map: &HashMap<String, String>) -> Result<Tags> {
    new_tags_internal(tag_map, false)
}

fn parse_query(text: &str) -> Result<HashMap<String, String>> {
    let mut map: HashMap<String, String> = HashMap::new();
    for (k, value) in url::form_urlencoded::parse(text.as_bytes()) {
        let k = k.into_owned();
        if map.contains_key(&k) {
            return Err(anyhow::Error::new(err_invalid_tag_key_unique()));
        }
        map.insert(k, value.into_owned());
    }
    Ok(map)
}

// Parse decodes HTTP query formatted string into tags which is limited by isObject.
// A query formatted string is like "key1=value1&key2=value2".
pub fn parse_text(text: &str, is_object: bool) -> Result<Tags> {
    let map = parse_query(text)?;
    new_tags_internal(&map, is_object)
}

// ParseObjectTags decodes HTTP query formatted string into tags. A query formatted string is like "key1=value1&key2=value2".
pub fn parse_object_tags(text: &str) -> Result<Tags> {
    parse_text(text, true)
}

// ParseBucketTags decodes HTTP query formatted string into bucket tags.
pub fn parse_bucket_tags(text: &str) -> Result<Tags> {
    parse_text(text, false)
}

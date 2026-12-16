//! Object and bucket tags: what is accepted, what is refused and the forms they are written in.
use s3lite_s3client::tags::{self, TagSet, Tags};
use std::collections::HashMap;

fn map(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

fn numbered(count: usize) -> String {
    (0..count)
        .map(|index| format!("name{index}=value"))
        .collect::<Vec<_>>()
        .join("&")
}

fn code_of(error: &anyhow::Error) -> String {
    error.downcast_ref::<tags::Error>().expect("a tag error").code()
}

#[test]
fn object_tags_are_read_from_a_query_and_written_sorted() {
    let parsed = tags::parse_object_tags("zone=b&area=a+1&empty=").expect("tags");
    assert_eq!(parsed.string(), "area=a+1&empty=&zone=b");
    assert_eq!((parsed.count(), parsed.to_map().len()), (3, 3));
    let mapped = tags::map_to_object_tags(&map(&[("area", "a 1")])).expect("tags");
    assert_eq!(mapped.to_map(), map(&[("area", "a 1")]));
}

#[test]
fn a_query_with_a_repeated_name_or_too_many_names_is_refused() {
    let repeated = tags::parse_object_tags("area=a&area=b").unwrap_err();
    assert_eq!(code_of(&repeated), "InvalidTag");
    let many = tags::parse_object_tags(&numbered(11)).unwrap_err();
    assert_eq!(
        (code_of(&many), many.to_string().contains("10")),
        ("BadRequest".into(), true)
    );
    assert_eq!(tags::parse_object_tags(&numbered(10)).expect("tags").count(), 10);
}

#[test]
fn names_and_values_outside_the_rules_are_refused() {
    let long = "a".repeat(129);
    let long_value = "v".repeat(257);
    for (name, value) in [
        ("", "a"),
        (long.as_str(), "a"),
        ("a!", "a"),
        ("a", "b!"),
        ("a", long_value.as_str()),
    ] {
        let refused = tags::map_to_object_tags(&map(&[(name, value)])).unwrap_err();
        assert_eq!(code_of(&refused), "InvalidTag", "{name}={value}");
    }
}

#[test]
fn a_set_replaces_a_value_unless_the_name_must_be_new() {
    let mut set = TagSet::default();
    set.set("area", "one", true).expect("set");
    set.set("area", "two", false).expect("replaced");
    assert_eq!((set.count(), set.to_map()), (1, map(&[("area", "two")])));
    let refused = set.set("area", "three", true).unwrap_err();
    assert_eq!(refused.code(), "InvalidTag");
}

#[test]
fn a_set_is_limited_by_what_it_tags() {
    for (is_object, limit) in [(true, 10), (false, 50)] {
        let mut set = TagSet {
            is_object,
            ..Default::default()
        };
        for index in 0..limit {
            set.set(&format!("name{index}"), "value", true).expect("set");
        }
        assert_eq!(set.set("over", "value", false).unwrap_err().code(), "BadRequest");
        set.set("name0", "other", false).expect("a known name is replaced");
    }
}

fn document(names: &[&str]) -> String {
    let tags: String = names
        .iter()
        .map(|name| format!("<Tag><Key>{name}</Key><Value>v</Value></Tag>"))
        .collect();
    format!("<Tagging><TagSet>{tags}</TagSet></Tagging>")
}

#[test]
fn documents_are_validated_when_read() {
    let bucket = tags::parse_bucket_xml(document(&["one", "two"]).as_bytes()).expect("tags");
    assert_eq!((bucket.count(), bucket.tag_set.is_object), (2, false));
    let object = tags::parse_object_xml(document(&["one"]).as_bytes()).expect("tags");
    assert!(object.tag_set.is_object);
    let repeated = tags::parse_bucket_xml(document(&["one", "one"]).as_bytes()).unwrap_err();
    assert_eq!(code_of(&repeated), "InvalidTag");
    assert!(tags::parse_object_xml(&b"\xff"[..]).is_err());
}

#[test]
fn more_tags_than_allowed_are_refused_by_the_check() {
    let names: Vec<String> = (0..51).map(|index| format!("name{index}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let too_many = tags::parse_bucket_xml(document(&names).as_bytes()).unwrap_err();
    assert_eq!(code_of(&too_many), "BadRequest");
    let too_many = tags::parse_object_xml(document(&names[..11]).as_bytes()).unwrap_err();
    assert_eq!(code_of(&too_many), "BadRequest");
    assert!(Tags::default().validate().is_ok());
}

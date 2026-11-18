//! `pkg::tags`: validation limits, XML and query parsing, round trips.
use s3lite_s3client::tags::*;
use std::collections::HashMap;

fn map(v: &[(&str, &str)]) -> HashMap<String, String> {
    v.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

#[test]
fn object_tags_from_map_are_validated_and_sorted() {
    let t = map_to_object_tags(&map(&[("b", "2"), ("a", "1")])).unwrap();
    assert_eq!(t.count(), 2);
    assert_eq!(t.to_query(), "a=1&b=2");
    assert_eq!(t.string(), "a=1&b=2");
    assert_eq!(format!("{t}"), "a=1&b=2");
    assert_eq!(t.tag_set.tags[0].to_string(), "a=1");
    assert!(t.contains_key("a") && !t.contains_key("z"));
    assert_eq!(t.to_map(), map(&[("a", "1"), ("b", "2")]));
    assert_eq!(t.map(), t.to_map());
    assert!(!t.is_blank());
    assert!(new_tags(&map(&[]), true).unwrap().is_blank());
}

#[test]
fn tag_count_limits_differ_for_object_and_bucket_tags() {
    let eleven: HashMap<String, String> = (0..11).map(|i| (format!("k{i}"), "v".to_string())).collect();
    let err = map_to_object_tags(&eleven).unwrap_err();
    let err = s3lite_errkit::find::<_, Error>(&err).expect("tags::Error");
    assert_eq!(err.code(), "BadRequest");
    assert_eq!(err.error(), "Tags cannot be more than 10");
    assert_eq!(err, &err_too_many_object_tags());
    assert_eq!(map_to_bucket_tags(&eleven).unwrap().count(), 11);
    let fifty_one: HashMap<String, String> = (0..51).map(|i| (format!("k{i}"), "v".to_string())).collect();
    let err = map_to_bucket_tags(&fifty_one).unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, Error>(&err).unwrap(), &err_too_many_tags());
    assert_eq!(err_too_many_tags().to_string(), "Tags cannot be more than 50");
}

#[test]
fn invalid_keys_and_values_are_rejected() {
    for bad in ["", "a#b", "a&b"] {
        let e = map_to_object_tags(&map(&[(bad, "v")])).unwrap_err();
        assert_eq!(s3lite_errkit::find::<_, Error>(&e).unwrap(), &err_invalid_tag_key(), "key {bad:?}");
    }
    let long_key = "k".repeat(129);
    assert!(map_to_object_tags(&map(&[(long_key.as_str(), "v")])).is_err());
    let long_val = "v".repeat(257);
    let e = map_to_object_tags(&map(&[("k", long_val.as_str())])).unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, Error>(&e).unwrap(), &err_invalid_tag_value());
    assert!(map_to_object_tags(&map(&[("k", "v#")])).is_err());
    assert!(map_to_object_tags(&map(&[("k", "")])).is_ok(), "an empty value is allowed");
    assert_eq!(err_invalid_tag_key().code(), "InvalidTag");
    assert_eq!(err_invalid_tag_value().error(), "The TagValue you have provided is invalid");
    assert_eq!(err_invalid_tag_key_unique().error(), "Cannot provide multiple Tags with the same key");
    let tag = Tag { key: String::new(), value: "x".into() };
    assert!(tag.is_blank());
    assert_eq!(tag.ensure_valid().unwrap_err(), err_invalid_tag_key());
    assert!(Tag { key: "k".into(), value: "v".into() }.ensure_valid().is_ok());
}

#[test]
fn set_and_remove_edit_in_place() {
    let mut t = new_tags(&map(&[]), true).unwrap();
    t.set("a", "1").unwrap();
    t.set("a", "2").unwrap();
    assert_eq!(t.to_map(), map(&[("a", "2")]));
    assert!(t.set("bad#", "x").is_err());
    assert!(t.set("a", "bad#").is_err());
    for i in 0..9 {
        t.set(&format!("k{i}"), "v").unwrap();
    }
    assert_eq!(t.count(), 10);
    assert_eq!(t.set("overflow", "v").unwrap_err(), err_too_many_object_tags());
    t.set("k1", "changed").unwrap();
    t.remove_entries("k1");
    t.remove_entries("never-there");
    assert_eq!(t.count(), 9);
    // bucket tags use the 50 limit
    let mut b = new_tags(&map(&[]), false).unwrap();
    for i in 0..50 {
        b.set(&format!("k{i}"), "v").unwrap();
    }
    assert_eq!(b.set("overflow", "v").unwrap_err(), err_too_many_tags());
}

#[test]
fn query_strings_parse_to_tags() {
    let t = parse_object_tags("b=2&a=1").unwrap();
    assert_eq!(t.to_query(), "a=1&b=2");
    assert_eq!(parse_bucket_tags("x=y").unwrap().count(), 1);
    assert!(parse_text("a=1&a=2", true).is_err(), "duplicate key");
    assert!(parse_text("k%23=1", true).is_err(), "invalid key after decoding");
    assert_eq!(parse_text("", true).unwrap().count(), 0);
}

#[test]
fn xml_round_trip() {
    let t = map_to_object_tags(&map(&[("a", "1"), ("b", "2")])).unwrap();
    let xml = t.marshal_xml().unwrap();
    let text = String::from_utf8(xml.clone()).unwrap();
    assert!(text.starts_with("<Tagging>") && text.contains("<Key>a</Key><Value>1</Value>"), "{}", text);
    assert_eq!(parse_object_xml(&xml[..]).unwrap().to_map(), t.to_map());
    assert_eq!(parse_bucket_xml(&xml[..]).unwrap().to_map(), t.to_map());
    let duplicate = "<Tagging><TagSet><Tag><Key>a</Key><Value>1</Value></Tag><Tag><Key>a</Key><Value>2</Value></Tag></TagSet></Tagging>";
    let e = parse_object_xml(duplicate.as_bytes()).unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, Error>(&e).unwrap(), &err_invalid_tag_key_unique());
    let bad_key = "<Tagging><TagSet><Tag><Key>a#</Key><Value>1</Value></Tag></TagSet></Tagging>";
    assert!(parse_bucket_xml(bad_key.as_bytes()).is_err());
    let mut many = String::from("<Tagging><TagSet>");
    for i in 0..11 {
        many.push_str(&format!("<Tag><Key>k{i}</Key><Value>v</Value></Tag>"));
    }
    many.push_str("</TagSet></Tagging>");
    assert_eq!(s3lite_errkit::find::<_, Error>(&parse_object_xml(many.as_bytes()).unwrap_err()).unwrap(), &err_too_many_object_tags());
    assert_eq!(parse_bucket_xml(many.as_bytes()).unwrap().count(), 11);
    let mut over = String::from("<Tagging><TagSet>");
    for i in 0..51 {
        over.push_str(&format!("<Tag><Key>k{i}</Key><Value>v</Value></Tag>"));
    }
    over.push_str("</TagSet></Tagging>");
    assert_eq!(s3lite_errkit::find::<_, Error>(&parse_bucket_xml(over.as_bytes()).unwrap_err()).unwrap(), &err_too_many_tags());
    assert!(parse_object_xml(&b"<Tagging><TagSet>"[..]).is_err(), "truncated xml");
    assert!(parse_object_xml(&[0xff, 0xfe][..]).is_err(), "not utf-8");
    assert!(parse_object_xml(&b"<Tagging/>"[..]).unwrap().is_blank());
}

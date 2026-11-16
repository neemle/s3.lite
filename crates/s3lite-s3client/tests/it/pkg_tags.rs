//! `pkg::tags`: validation limits, XML and query parsing, round trips.
use s3lite_s3client::tags::*;
use std::collections::HashMap;

fn map(v: &[(&str, &str)]) -> HashMap<String, String> {
    v.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

#[test]
fn object_tags_from_map_are_validated_and_sorted() {
    let t = MapToObjectTags(&map(&[("b", "2"), ("a", "1")])).unwrap();
    assert_eq!(t.Count(), 2);
    assert_eq!(t.ToQuery(), "a=1&b=2");
    assert_eq!(t.String(), "a=1&b=2");
    assert_eq!(format!("{}", t), "a=1&b=2");
    assert_eq!(t.TagSet.Tags[0].to_string(), "a=1");
    assert!(t.ContainsKey("a") && !t.ContainsKey("z"));
    assert_eq!(t.ToMap(), map(&[("a", "1"), ("b", "2")]));
    assert_eq!(t.Map(), t.ToMap());
    assert!(!t.IsEmpty());
    assert!(NewTags(&map(&[]), true).unwrap().IsEmpty());
}

#[test]
fn tag_count_limits_differ_for_object_and_bucket_tags() {
    let eleven: HashMap<String, String> = (0..11).map(|i| (format!("k{}", i), "v".to_string())).collect();
    let err = MapToObjectTags(&eleven).unwrap_err();
    let err = s3lite_errkit::find::<_, Error>(&err).expect("tags::Error");
    assert_eq!(err.Code(), "BadRequest");
    assert_eq!(err.Error(), "Tags cannot be more than 10");
    assert_eq!(err, &ErrTooManyObjectTags());
    assert_eq!(MapToBucketTags(&eleven).unwrap().Count(), 11);
    let fifty_one: HashMap<String, String> = (0..51).map(|i| (format!("k{}", i), "v".to_string())).collect();
    let err = MapToBucketTags(&fifty_one).unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, Error>(&err).unwrap(), &ErrTooManyTags());
    assert_eq!(ErrTooManyTags().to_string(), "Tags cannot be more than 50");
}

#[test]
fn invalid_keys_and_values_are_rejected() {
    for bad in ["", "a#b", "a&b"] {
        let e = MapToObjectTags(&map(&[(bad, "v")])).unwrap_err();
        assert_eq!(s3lite_errkit::find::<_, Error>(&e).unwrap(), &ErrInvalidTagKey(), "key {:?}", bad);
    }
    let long_key = "k".repeat(129);
    assert!(MapToObjectTags(&map(&[(long_key.as_str(), "v")])).is_err());
    let long_val = "v".repeat(257);
    let e = MapToObjectTags(&map(&[("k", long_val.as_str())])).unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, Error>(&e).unwrap(), &ErrInvalidTagValue());
    assert!(MapToObjectTags(&map(&[("k", "v#")])).is_err());
    assert!(MapToObjectTags(&map(&[("k", "")])).is_ok(), "an empty value is allowed");
    assert_eq!(ErrInvalidTagKey().Code(), "InvalidTag");
    assert_eq!(ErrInvalidTagValue().Error(), "The TagValue you have provided is invalid");
    assert_eq!(ErrInvalidTagKeyUnique().Error(), "Cannot provide multiple Tags with the same key");
    let tag = Tag { Key: String::new(), Value: "x".into() };
    assert!(tag.IsEmpty());
    assert_eq!(tag.Validate().unwrap_err(), ErrInvalidTagKey());
    assert!(Tag { Key: "k".into(), Value: "v".into() }.Validate().is_ok());
}

#[test]
fn set_and_remove_edit_in_place() {
    let mut t = NewTags(&map(&[]), true).unwrap();
    t.Set("a", "1").unwrap();
    t.Set("a", "2").unwrap();
    assert_eq!(t.ToMap(), map(&[("a", "2")]));
    assert!(t.Set("bad#", "x").is_err());
    assert!(t.Set("a", "bad#").is_err());
    for i in 0..9 {
        t.Set(&format!("k{}", i), "v").unwrap();
    }
    assert_eq!(t.Count(), 10);
    assert_eq!(t.Set("overflow", "v").unwrap_err(), ErrTooManyObjectTags());
    t.Set("k1", "changed").unwrap();
    t.Remove("k1");
    t.Remove("never-there");
    assert_eq!(t.Count(), 9);
    // bucket tags use the 50 limit
    let mut b = NewTags(&map(&[]), false).unwrap();
    for i in 0..50 {
        b.Set(&format!("k{}", i), "v").unwrap();
    }
    assert_eq!(b.Set("overflow", "v").unwrap_err(), ErrTooManyTags());
}

#[test]
fn query_strings_parse_to_tags() {
    let t = ParseObjectTags("b=2&a=1").unwrap();
    assert_eq!(t.ToQuery(), "a=1&b=2");
    assert_eq!(ParseBucketTags("x=y").unwrap().Count(), 1);
    assert!(Parse("a=1&a=2", true).is_err(), "duplicate key");
    assert!(Parse("k%23=1", true).is_err(), "invalid key after decoding");
    assert_eq!(Parse("", true).unwrap().Count(), 0);
}

#[test]
fn xml_round_trip() {
    let t = MapToObjectTags(&map(&[("a", "1"), ("b", "2")])).unwrap();
    let xml = t.MarshalXML().unwrap();
    let text = String::from_utf8(xml.clone()).unwrap();
    assert!(text.starts_with("<Tagging>") && text.contains("<Key>a</Key><Value>1</Value>"), "{}", text);
    assert_eq!(ParseObjectXML(&xml[..]).unwrap().ToMap(), t.ToMap());
    assert_eq!(ParseBucketXML(&xml[..]).unwrap().ToMap(), t.ToMap());
    let duplicate = "<Tagging><TagSet><Tag><Key>a</Key><Value>1</Value></Tag><Tag><Key>a</Key><Value>2</Value></Tag></TagSet></Tagging>";
    let e = ParseObjectXML(duplicate.as_bytes()).unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, Error>(&e).unwrap(), &ErrInvalidTagKeyUnique());
    let bad_key = "<Tagging><TagSet><Tag><Key>a#</Key><Value>1</Value></Tag></TagSet></Tagging>";
    assert!(ParseBucketXML(bad_key.as_bytes()).is_err());
    let mut many = String::from("<Tagging><TagSet>");
    for i in 0..11 {
        many.push_str(&format!("<Tag><Key>k{}</Key><Value>v</Value></Tag>", i));
    }
    many.push_str("</TagSet></Tagging>");
    assert_eq!(s3lite_errkit::find::<_, Error>(&ParseObjectXML(many.as_bytes()).unwrap_err()).unwrap(), &ErrTooManyObjectTags());
    assert_eq!(ParseBucketXML(many.as_bytes()).unwrap().Count(), 11);
    let mut over = String::from("<Tagging><TagSet>");
    for i in 0..51 {
        over.push_str(&format!("<Tag><Key>k{}</Key><Value>v</Value></Tag>", i));
    }
    over.push_str("</TagSet></Tagging>");
    assert_eq!(s3lite_errkit::find::<_, Error>(&ParseBucketXML(over.as_bytes()).unwrap_err()).unwrap(), &ErrTooManyTags());
    assert!(ParseObjectXML(&b"<Tagging><TagSet>"[..]).is_err(), "truncated xml");
    assert!(ParseObjectXML(&[0xff, 0xfe][..]).is_err(), "not utf-8");
    assert!(ParseObjectXML(&b"<Tagging/>"[..]).unwrap().IsEmpty());
}

//! Small units of the helper packages and the data types: string sets, encryption descriptors, tags, options, URLs,
//! transports, credentials of the signer.
use anyhow::anyhow;
use crate::pkg::encrypt::{ServerSide, new_sse, new_ssec, new_ssekms};
use base64::Engine as _;
use crate::pkg::set::{StringSet, create_string_set};
use crate::pkg::tags::{Tag, TagSet, Tags, parse_bucket_xml, parse_object_tags, parse_text};
use crate::{GetObjectOptions, IntoClientTransport, TransportHandle, URL};
use std::collections::HashMap;
use std::sync::Arc;

fn set_of(texts: &[&str]) -> StringSet {
    create_string_set(texts.to_vec())
}

#[test]
fn string_sets_combine_filter_and_compare() {
    let left = set_of(&["a", "b", "c"]);
    let right = set_of(&["b", "c", "d"]);
    assert_eq!(left.intersection(&right).to_slice(), ["b", "c"]);
    assert_eq!(left.difference(&right).to_slice(), ["a"]);
    assert_eq!(left.union(right.clone()).to_slice(), ["a", "b", "c", "d"]);
    assert!(left.equals(set_of(&["c", "b", "a"])) && !left.equals(&right));
    assert!(StringSet::default().is_blank() && !left.is_blank());
    assert_eq!(left.func_match(|element, pattern| element > pattern, "a").to_slice(), ["b", "c"]);
    assert_eq!(left.apply_func(|element| element.to_uppercase()).to_slice(), ["A", "B", "C"]);
}

#[test]
fn string_sets_are_json_arrays_that_read_every_shape() {
    assert_eq!(serde_json::to_string(&set_of(&["b", "a"])).unwrap(), "[\"a\",\"b\"]");
    assert_eq!(serde_json::from_str::<StringSet>("[\"x\",\"y\",\"x\"]").unwrap(), set_of(&["x", "y"]));
    assert_eq!(serde_json::from_str::<StringSet>("\"one\"").unwrap(), set_of(&["one"]));
    assert_eq!(serde_json::from_str::<StringSet>("null").unwrap(), StringSet::default());
    assert_eq!(serde_json::from_str::<StringSet>("[]").unwrap(), StringSet::default());
    let error = serde_json::from_str::<StringSet>("5").unwrap_err().to_string();
    assert!(error.contains("a string or an array of strings"), "{error}");
    assert!(serde_json::from_str::<StringSet>("[1]").is_err());
    let owned: StringSet = serde_json::from_value(serde_json::Value::String("owned".into())).unwrap();
    assert_eq!(owned, set_of(&["owned"]));
    assert_eq!(serde_json::from_value::<StringSet>(serde_json::json!(["b", "a"])).unwrap(), set_of(&["a", "b"]));
}

fn headers_of(descriptor: &ServerSide) -> HashMap<String, String> {
    let mut headers = HashMap::new();
    descriptor.marshal(&mut headers);
    headers
}

#[test]
fn server_side_encryption_headers() {
    let managed = new_sse();
    assert_eq!(headers_of(&managed), HashMap::from([("X-Amz-Server-Side-Encryption".to_string(), "AES256".to_string())]));
    // KMS: the key id and the context are optional, the context is the base64 of the JSON with sorted keys
    let context = HashMap::from([("b".to_string(), "2".to_string()), ("a".to_string(), "1".to_string())]);
    let full = headers_of(&new_ssekms("key-1", Some(context)));
    assert_eq!(full["X-Amz-Server-Side-Encryption"], "aws:kms");
    assert_eq!(full["X-Amz-Server-Side-Encryption-Aws-Kms-Key-Id"], "key-1");
    assert_eq!(full["X-Amz-Server-Side-Encryption-Context"], "eyJhIjoiMSIsImIiOiIyIn0=");
    assert_eq!(headers_of(&new_ssekms("", None)).len(), 1, "the default key without a context sends only the algorithm");
    // SSE-C: a 256 bit key, sent with its MD5
    assert_eq!(new_ssec(&[1u8; 31]).unwrap_err().to_string(), "encrypt: SSE-C key must be 256 bit long");
    let customer = headers_of(&new_ssec(&[7u8; 32]).unwrap());
    assert_eq!(customer["X-Amz-Server-Side-Encryption-Customer-Algorithm"], "AES256");
    assert_eq!(customer["X-Amz-Server-Side-Encryption-Customer-Key"], "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=");
    assert_eq!(customer["X-Amz-Server-Side-Encryption-Customer-Key-Md5"].len(), 24);
    // the same headers through a callback
    let mut visited = Vec::new();
    managed.marshal_to(|name, value| visited.push((name.to_string(), value.to_string())));
    assert_eq!(visited, [("X-Amz-Server-Side-Encryption".to_string(), "AES256".to_string())]);
}

#[test]
fn tag_validation_limits_and_text_forms() {
    let mut tag_set = TagSet::default();
    assert_eq!(tag_set.set("", "v", false).unwrap_err().to_string(), "The TagKey you have provided is invalid");
    assert_eq!(tag_set.set(&"k".repeat(129), "v", false).unwrap_err().to_string(), "The TagKey you have provided is invalid");
    assert_eq!(tag_set.set("bad#key", "v", false).unwrap_err().to_string(), "The TagKey you have provided is invalid");
    assert_eq!(tag_set.set("k", &"v".repeat(257), false).unwrap_err().to_string(), "The TagValue you have provided is invalid");
    assert_eq!(tag_set.set("k", "bad#value", false).unwrap_err().to_string(), "The TagValue you have provided is invalid");
    tag_set.set("empty", "", false).unwrap();
    // object tags are limited to 10, bucket tags to 50
    for count in 0..9 {
        tag_set.set(&format!("key{count}"), "v", false).unwrap();
    }
    let error = tag_set.set("one-too-many", "v", false);
    assert!(error.is_ok(), "bucket tag sets hold up to 50");
    let mut object_tags = TagSet { is_object: true, ..Default::default() };
    for count in 0..10 {
        object_tags.set(&format!("key{count}"), "v", false).unwrap();
    }
    let error = object_tags.set("eleventh", "v", false).unwrap_err();
    assert_eq!((error.code().as_str(), error.to_string().as_str()), ("BadRequest", "Tags cannot be more than 10"));
    object_tags.set("key0", "changed", false).unwrap();
    let mut bucket_tags = TagSet::default();
    for count in 0..50 {
        bucket_tags.set(&format!("key{count}"), "v", false).unwrap();
    }
    assert_eq!(bucket_tags.set("fifty-first", "v", false).unwrap_err().to_string(), "Tags cannot be more than 50");

    // whole documents are validated: counts, characters and duplicates
    let many = |count: usize, is_object: bool| Tags { tag_set: TagSet { tags: (0..count).map(|index| Tag { key: format!("k{index}"), value: "v".into() }).collect(), is_object } };
    assert!(many(10, true).validate().is_ok() && many(50, false).validate().is_ok());
    assert_eq!(many(11, true).validate().unwrap_err().to_string(), "Tags cannot be more than 10");
    assert_eq!(many(51, false).validate().unwrap_err().to_string(), "Tags cannot be more than 50");
    let duplicate = Tags { tag_set: TagSet { tags: vec![Tag { key: "k".into(), value: "1".into() }, Tag { key: "k".into(), value: "2".into() }], is_object: false } };
    assert_eq!(duplicate.validate().unwrap_err().to_string(), "Cannot provide multiple Tags with the same key");

    // the query form is sorted, parsing refuses duplicates and bad tags
    let tags = parse_object_tags("b=2&a=1").unwrap();
    assert_eq!((tags.string(), tags.count()), ("a=1&b=2".to_string(), 2));
    assert_eq!(tags.to_map()["b"], "2");
    assert_eq!(parse_object_tags("a=1&a=2").unwrap_err().to_string(), "Cannot provide multiple Tags with the same key");
    assert!(parse_object_tags("bad%23key=1").is_err());
    assert!(parse_text(&"a=1&".repeat(60), false).is_err());
    assert_eq!(parse_text("", false).unwrap().count(), 0);
    assert_eq!(parse_bucket_xml("<Tagging><TagSet><Tag><Key>k</Key><Value>v</Value></Tag></TagSet></Tagging>".as_bytes()).unwrap().to_map()["k"], "v");
    assert!(parse_bucket_xml("<Tagging><TagSet><Tag><Key>#</Key><Value>v</Value></Tag></TagSet></Tagging>".as_bytes()).is_err());
    assert!(parse_bucket_xml(&[0xffu8, 0xfe][..]).is_err(), "not UTF-8");
    assert!(parse_bucket_xml("<Tagging>".as_bytes()).is_err());
}

#[test]
fn get_options_carry_headers_and_encryption() {
    let mut options = GetObjectOptions::default();
    options.set("X-Custom", "v");
    options.set_match_e_tag("abc").unwrap();
    options.server_side_encryption = Some(new_sse());
    let header = options.header();
    assert_eq!(header["X-Custom"], ["v"]);
    assert_eq!(header["If-Match"], ["\"abc\""]);
    assert_eq!(header["X-Amz-Server-Side-Encryption"], ["AES256"]);
    assert_eq!(GetObjectOptions::default().header().len(), 0);
}

#[test]
fn urls_print_and_convert() {
    let url = URL { scheme: "https".into(), host: "example.com:9000".into(), path: "/p".into(), raw_query: "a=b".into() };
    assert_eq!(url.to_string(), "https://example.com:9000/p?a=b");
    let net = url.to_net_url();
    assert_eq!((net.scheme.as_str(), net.host.as_str(), net.path.as_str(), net.raw_query.as_str()), ("https", "example.com:9000", "/p", "a=b"));
    // a port is only a port when all of it is digits
    assert_eq!((URL { host: "host:80a".into(), ..Default::default() }.hostname(), URL { host: "host:80a".into(), ..Default::default() }.port()), ("host:80a".to_string(), String::new()));
    assert_eq!((URL { host: "host:".into(), ..Default::default() }.hostname(), URL { host: "host:".into(), ..Default::default() }.port()), ("host:".to_string(), String::new()));
    assert!(crate::is_network_or_host_down(&anyhow::anyhow!("dial tcp 10.0.0.1:80: i/o timeout"), false));
}

#[test]
fn transports_come_from_nothing_an_arc_an_option_or_a_reqwest_client() {
    assert!(().into_client_transport().is_none());
    let transport: Arc<dyn crate::RoundTripper> = Arc::new(reqwest::Client::new());
    assert!(transport.clone().into_client_transport().is_some());
    assert!(Some(transport).into_client_transport().is_some());
    assert!(None::<Arc<dyn crate::RoundTripper>>.into_client_transport().is_none());
    assert!(reqwest::Client::new().into_client_transport().is_some());
    assert_eq!(format!("{:?}", TransportHandle(None)), "TransportHandle(default)");
    assert_eq!(format!("{:?}", TransportHandle(reqwest::Client::new().into_client_transport())), "TransportHandle(custom)");
}

#[test]
fn headers_are_a_map_of_canonical_names() {
    let mut header = crate::Header::default();
    header.add_entry("x-amz-meta-a", "1");
    header.add_entry("X-Amz-Meta-A", "2");
    assert_eq!(header["X-Amz-Meta-A"], ["1", "2"]);
    header.clear();
    assert!(header.is_empty(), "the map can be changed through the header");
}

//! Tests of [`super::vendor_serde`].
use crate::vendor_key;
use serde::{Deserialize, Serialize};

vendor_key!(release_key, Ident::name("_release"));

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Report {
    before: u8,
    #[serde(flatten, with = "release_key")]
    release: String,
    after: u8,
}

#[test]
fn the_key_carries_the_vendor_name_and_stands_where_the_field_is() {
    let report = Report { before: 1, release: "r".into(), after: 2 };
    let text = serde_json::to_string(&report).unwrap();
    assert_eq!(text, r#"{"before":1,"s3lite_release":"r","after":2}"#);
    assert_eq!(release_key::KEY.get(), "s3lite_release");
    assert_eq!(serde_json::from_str::<Report>(&text).unwrap(), report);
}

#[test]
fn a_document_without_the_key_gives_the_default_and_other_keys_are_passed_over() {
    let read: Report = serde_json::from_str(r#"{"other":[1,2],"before":3}"#).unwrap();
    assert_eq!(read, Report { before: 3, ..Default::default() });
}

#[test]
fn a_value_of_the_wrong_shape_and_a_document_that_is_no_map_are_refused() {
    assert!(serde_json::from_str::<Report>(r#"{"s3lite_release":5}"#).is_err());
    let error = release_key::deserialize::<String, _>(&mut serde_json::Deserializer::from_str("7")).unwrap_err().to_string();
    assert!(error.contains("a map that may hold \"s3lite_release\""), "{error}");
    // the same reader of a map, from the document it is given: other entries are passed over and the entry is found
    let found = release_key::deserialize::<String, _>(&mut serde_json::Deserializer::from_str(r#"{"a":1,"s3lite_release":"r"}"#));
    assert_eq!(found.unwrap(), "r");
    for cut in [r#"{"#, r#"{"a":"#, r#"{"s3lite_release":"#] {
        assert!(release_key::deserialize::<String, _>(&mut serde_json::Deserializer::from_str(cut)).is_err(), "{cut}");
    }
}

#[test]
fn a_writer_that_fails_ends_the_writing() {
    struct Full(usize);
    impl std::io::Write for Full {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.len() > self.0 {
                return Err(std::io::Error::other("full"));
            }
            self.0 -= bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    std::io::Write::flush(&mut Full(0)).expect("nothing to flush");
    let whole = r#"{"s3lite_release":"value"}"#.len();
    for room in 0..=whole {
        let mut serializer = serde_json::Serializer::new(Full(room));
        assert_eq!(release_key::serialize("value", &mut serializer).is_ok(), room == whole, "{room} bytes");
    }
}

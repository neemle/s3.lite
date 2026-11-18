//! Small contract corners of the helper packages and data types.
use s3lite_s3client::replication::MetricName;
use s3lite_s3client::set::{create_string_set, StringSet};
use s3lite_s3client::tags::{self, err_invalid_tag_key_unique};
use s3lite_s3client::{URL};
use serde::de::{Deserialize, Deserializer, Visitor};
use std::collections::{BTreeSet, HashSet};

#[test]
fn adding_an_existing_tag_with_fail_on_exist_is_a_duplicate_error() {
    let mut set = tags::TagSet::default();
    set.set("k", "v", true).unwrap();
    assert_eq!(set.set("k", "other", true).unwrap_err(), err_invalid_tag_key_unique());
    set.set("k", "other", false).unwrap();
    assert_eq!(set.count(), 1);
    assert_eq!(set.to_map().get("k").map(String::as_str), Some("other"));
    set.remove("k");
    assert_eq!(set.count(), 0);
}

#[test]
fn metric_names_hash_and_order() {
    let a = MetricName::from("a");
    let b = MetricName::from("b");
    assert!(a < b);
    assert_eq!(a.cmp(&b), std::cmp::Ordering::Less);
    let hs: HashSet<MetricName> = [a.clone(), b.clone(), a.clone()].into_iter().collect();
    assert_eq!(hs.len(), 2);
    let bs: BTreeSet<MetricName> = [b, a].into_iter().collect();
    assert_eq!(bs.iter().next().unwrap().0, "a");
    assert_eq!(MetricName::default().0, "");
    assert_eq!(serde_json::from_str::<MetricName>("\"Total\"").unwrap(), MetricName::from("Total"));
}

/// A deserializer that reports an absent value through `visit_none` / the value through `visit_some`.
struct OptionLike<'a>(Option<&'a str>);

impl<'de, 'a> Deserializer<'de> for OptionLike<'a> {
    type Error = serde::de::value::Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        match self.0 {
            None => visitor.visit_none(),
            Some(s) => {
                let inner: serde::de::value::StrDeserializer<'_, Self::Error> = serde::de::IntoDeserializer::into_deserializer(s);
                visitor.visit_some(inner)
            }
        }
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf option unit unit_struct
        newtype_struct seq tuple tuple_struct map struct enum identifier ignored_any
    }
}

#[test]
fn string_sets_accept_option_like_inputs() {
    assert_eq!(StringSet::deserialize(OptionLike(None)).unwrap(), StringSet::default());
    assert_eq!(StringSet::deserialize(OptionLike(Some("one"))).unwrap(), create_string_set("one"));
}

#[test]
fn an_unterminated_ipv6_host_is_returned_as_is() {
    let u = URL { host: "[::1".into(), ..Default::default() };
    assert_eq!(u.hostname(), "[::1");
    assert_eq!(u.port(), "");
}

//! Small contract corners of the helper packages and data types.
use s3lite_s3client::replication::MetricName;
use s3lite_s3client::set::{create_string_set, StringSet};
use s3lite_s3client::tags;
use s3lite_s3client::{URL};
use serde::de::{Deserialize, Deserializer, Visitor};
use std::collections::{BTreeSet, HashSet};

#[test]
fn adding_an_existing_tag_with_fail_on_exist_is_a_duplicate_error() {
    let mut set = tags::TagSet::default();
    set.set("k", "v", true).unwrap();
    assert_eq!(set.set("k", "other", true).unwrap_err().to_string(), "Cannot provide multiple Tags with the same key");
    set.set("k", "other", false).unwrap();
    assert_eq!(set.count(), 1);
    assert_eq!(set.to_map().get("k").map(String::as_str), Some("other"));
}

#[test]
fn metric_names_hash_and_order() {
    let metric_name = MetricName::from("a");
    let other_metric_name = MetricName::from("b");
    assert!(metric_name < other_metric_name);
    assert_eq!(metric_name.cmp(&other_metric_name), std::cmp::Ordering::Less);
    let hs: HashSet<MetricName> = [metric_name.clone(), other_metric_name.clone(), metric_name.clone()].into_iter().collect();
    assert_eq!(hs.len(), 2);
    let bs: BTreeSet<MetricName> = [other_metric_name, metric_name].into_iter().collect();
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
            Some(text) => {
                let inner: serde::de::value::StrDeserializer<'_, Self::Error> = serde::de::IntoDeserializer::into_deserializer(text);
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
    assert_eq!(StringSet::deserialize(OptionLike(Some("one"))).unwrap(), create_string_set(["one"]));
}

#[test]
fn an_unterminated_ipv6_host_is_returned_as_is() {
    let url = URL { host: "[::1".into(), ..Default::default() };
    assert_eq!(url.hostname(), "[::1");
    assert_eq!(url.port(), "");
}

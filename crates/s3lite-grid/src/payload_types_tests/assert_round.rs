use crate::internal::grid::*;
use std::collections::HashMap;
use std::sync::Arc;
use crate::payload_types_tests::document::Document;
use crate::payload_types_tests::unserializable::Unserializable;

fn map(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

fn assert_mss_holds_strings_by_key() -> MSS {
    let mut values = new_mss();
    assert_eq!(values.get_value("missing"), "");
    values.set("b key", "v&1");
    values.set("a", "x");
    assert_eq!(values.get_value("a"), "x");
    assert_eq!(values.to_query(), "?a=x&b+key=v%261");
    assert_eq!(MSS(None).to_query(), "");
    assert_eq!(new_mss_with(HashMap::new()).to_query(), "");
    assert_eq!(MSS(None).get_value("a"), "");
    values
}

fn assert_mss_round_trips_and_takes_nil(values: &MSS) {
    let wire = values.marshal_msg(Vec::new()).unwrap();
    assert!(values.msgsize() >= wire.len());
    let mut back = MSS(Some(map(&[("stale", "entry")])));
    assert!(back.unmarshal_msg(&wire).unwrap().is_empty());
    assert_eq!(back, *values);

    let nil = MSS(None).marshal_msg(Vec::new()).unwrap();
    assert_eq!(nil, vec![0xc0]);
    assert_eq!(MSS(None).msgsize(), 1);
    let mut taken = values.clone();
    assert!(taken.unmarshal_msg(&nil).unwrap().is_empty());
    assert_eq!(taken, MSS(None));
}

fn assert_mss_recycles() {
    let mut empty = MSS(None);
    empty.set("k", "v");
    assert_eq!(empty.get_value("k"), "v");
    empty.recycle();
    assert_eq!(empty, MSS(None));
    empty.recycle();
}

#[test]
fn mss_holds_strings_by_key_and_round_trips_with_nil_and_empty() {
    let values = assert_mss_holds_strings_by_key();
    assert_mss_round_trips_and_takes_nil(&values);
    assert_mss_recycles();
}

#[test]
fn mss_refuses_what_is_not_a_map_of_strings() {
    let mut target = MSS(None);
    assert!(target.unmarshal_msg(&[]).is_err());
    assert!(target.unmarshal_msg(&[0x01]).is_err());
    // a map of one entry whose value is a number
    assert!(target.unmarshal_msg(&[0x81, 0xa1, b'k', 0x05]).is_err());
    // a key that is not a string
    assert!(target.unmarshal_msg(&[0x81, 0x01, 0xa1, b'v']).is_err());
    // more entries announced than bytes follow
    assert!(target.unmarshal_msg(&[0xdf, 0xff, 0xff, 0xff, 0xff]).is_err());
    // a string that is not UTF-8
    assert!(target.unmarshal_msg(&[0x81, 0xa1, 0xff, 0xa1, b'v']).is_err());
    // a string longer than the bytes that are left
    assert!(target.unmarshal_msg(&[0x81, 0xa5, b'k']).is_err());
}

fn assert_bytes_constructors() {
    assert_eq!(new_bytes().0, Some(vec![]));
    assert_eq!(new_bytes_with_copy_of(None), Bytes(None));
    let copy = new_bytes_with_copy_of(Some(b"abc"));
    assert_eq!(copy.0.as_deref(), Some(&b"abc"[..]));
}

fn assert_bytes_unmarshal_into_every_target(wire: &[u8], length: usize) {
    // into nothing, into a buffer that is too small, into one that is big enough
    for mut target in [Bytes(None), new_bytes_with(Vec::new()), new_bytes_with(Vec::with_capacity(length + 8)), new_bytes()] {
        assert!(target.unmarshal_msg(wire).unwrap().is_empty());
        assert_eq!(target.0.as_deref(), Some(&vec![7u8; length][..]));
    }
}

fn assert_bytes_of_every_size_round_trip() {
    for length in [0usize, 3, 4096, 3 << 20] {
        let value = new_bytes_with(vec![7u8; length]);
        let wire = value.marshal_msg(Vec::new()).unwrap();
        assert!(value.msgsize() >= length);
        assert_bytes_unmarshal_into_every_target(&wire, length);
    }
}

fn assert_bytes_nil_recycle_and_garbage() {
    let nil = Bytes(None).marshal_msg(Vec::new()).unwrap();
    assert_eq!((nil.as_slice(), Bytes(None).msgsize()), (&[0xc0u8][..], 1));
    let mut target = new_bytes_with(vec![1, 2, 3]);
    assert!(target.unmarshal_msg(&nil).unwrap().is_empty());
    assert_eq!(target, Bytes(None));
    let mut target = new_bytes_with(vec![1, 2, 3]);
    target.recycle();
    assert_eq!(target, Bytes(None));
    target.recycle();
    assert!(target.unmarshal_msg(&[0xa1, b'x']).is_err());
    assert!(target.unmarshal_msg(&[0xc4, 0x05, 1]).is_err());
}

#[test]
fn bytes_round_trip_nil_empty_and_buffers_of_every_size() {
    assert_bytes_constructors();
    assert_bytes_of_every_size_round_trip();
    assert_bytes_nil_recycle_and_garbage();
}

fn url_values_sample() -> HashMap<String, Vec<String>> {
    HashMap::from([("a".to_string(), vec!["1".to_string(), "2".to_string()]), ("b".to_string(), vec![])])
}

fn assert_url_values_hold_maps() {
    let values = new_url_values();
    assert!(values.get_all_values().0.is_empty());
    let all = url_values_sample();
    let values = new_url_values_with(all.clone());
    assert_eq!(values.get_all_values().0, all);
    assert_eq!(URLValues(None).get_all_values().0, HashMap::new());
}

fn assert_url_values_round_trip() {
    let all = url_values_sample();
    let mut values = new_url_values_with(all.clone());
    let wire = values.marshal_msg(Vec::new()).unwrap();
    assert!(values.msgsize() >= wire.len());
    let mut back = URLValues(Some(HashMap::from([("stale".to_string(), vec![])])));
    assert!(back.unmarshal_msg(&wire).unwrap().is_empty());
    assert_eq!(back.0, Some(all));
    let mut fresh = URLValues(None);
    assert!(fresh.unmarshal_msg(&wire).unwrap().is_empty());
    assert_eq!(URLValues(None).marshal_msg(Vec::new()).unwrap(), vec![0x80]);
    assert_eq!(URLValues(None).msgsize(), 5);
    values.recycle();
    assert_eq!(values.0, None);
    values.recycle();
}

fn assert_url_values_refuse_garbage() {
    let mut target = URLValues(None);
    assert!(target.unmarshal_msg(&[]).is_err());
    assert!(target.unmarshal_msg(&[0x81, 0x01]).is_err());
    assert!(target.unmarshal_msg(&[0x81, 0xa1, b'k', 0x01]).is_err());
    assert!(target.unmarshal_msg(&[0x81, 0xa1, b'k', 0x91, 0x01]).is_err());
    assert!(target.unmarshal_msg(&[0x81, 0xa1, b'k', 0x92, 0xa1, b'v']).is_err());
}

#[test]
fn url_values_round_trip_and_refuse_garbage() {
    assert_url_values_hold_maps();
    assert_url_values_round_trip();
    assert_url_values_refuse_garbage();
}

fn assert_json_value_holds_and_writes(pool: &Arc<JSONPool<Document>>) -> (JSON<Document>, Vec<u8>) {
    let mut value = pool.new_json();
    assert_eq!(value.value_or_zero(), Document::default());
    value.value().name = "doc".to_string();
    value.value().count = 3;
    assert_eq!(value.value_or_zero(), Document { name: "doc".into(), count: 3 });
    let wire = value.marshal_msg(Vec::new()).unwrap();
    assert!(value.msgsize() > 0);
    // the JSON text with the newline the reference's Encoder appends
    let text = msgpack_bin(&wire);
    assert_eq!(text, b"{\"name\":\"doc\",\"count\":3}\n");
    (value, wire)
}

fn assert_json_value_reads_and_recycles(pool: &Arc<JSONPool<Document>>, value: &JSON<Document>, wire: &[u8]) {
    let mut back = pool.new_json();
    assert!(back.unmarshal_msg(wire).unwrap().is_empty());
    assert_eq!(back.value_or_zero(), value.value_or_zero());
    // into a value that is set already
    assert!(back.unmarshal_msg(wire).unwrap().is_empty());
    back.set(Some(Box::new(Document { name: "set".into(), count: 1 })));
    assert_eq!(back.value_or_zero().name, "set");
    back.recycle();
    back.recycle();
    assert_eq!(back.value_or_zero(), Document::default());
    let recycled = pool.new_json_with(Box::new(Document { name: "x".into(), count: 9 }));
    assert_eq!(recycled.value_or_zero().count, 9);
}

fn assert_json_value_reads_nil_and_refuses_broken(pool: &Arc<JSONPool<Document>>) {
    let nil = pool.new_json().marshal_msg(Vec::new()).unwrap();
    assert_eq!(nil, vec![0xc0]);
    let mut set = pool.new_json_with(Box::new(Document::default()));
    assert!(set.unmarshal_msg(&nil).unwrap().is_empty());
    assert!(set.val.is_none());

    let mut broken = pool.new_json();
    assert!(broken.unmarshal_msg(&s3lite_msgp::append_bytes(Vec::new(), b"{\"name\":\"x\",\"count\":1}")).is_ok());
    assert!(broken.unmarshal_msg(&[0xc4, 0x01, b'{']).is_err());
    assert!(broken.unmarshal_msg(&[0x01]).is_err());
    let mut default_value: JSON<Document> = JSON::default();
    assert_eq!(default_value.value().count, 0);
    recycles_through_the_trait::<JSON<Document>>();
}

#[test]
fn json_values_are_json_in_a_msgp_bin_and_recycle_into_their_pool() {
    let pool = new_json_pool::<Document>();
    let (value, wire) = assert_json_value_holds_and_writes(&pool);
    assert_json_value_reads_and_recycles(&pool, &value, &wire);
    assert_json_value_reads_nil_and_refuses_broken(&pool);
}

// Every payload container can hand itself to a typed handler as a `Recycler`.
pub(super) fn recycles_through_the_trait<T: RoundTripper>() {
    let mut value = T::default();
    assert!(value.as_recycler().is_some());
    value.as_recycler().unwrap().recycle();
    // and the typed handlers write and read it through the trait
    let mut wire = RoundTripper::marshal_msg(&value, vec![]).unwrap();
    let _ = RoundTripper::msgsize(&value);
    wire.extend_from_slice(b"rest");
    let mut other = T::default();
    assert_eq!(RoundTripper::unmarshal_msg(&mut other, &wire).unwrap(), b"rest");
}

fn msgpack_bin(wire: &[u8]) -> &[u8] {
    let (data, rest) = s3lite_msgp::read_bytes_zc(wire).unwrap();
    assert!(rest.is_empty());
    data
}

#[test]
fn a_json_value_that_cannot_be_written_is_an_error_and_its_pool_expects_no_bytes() {
    let pool = new_json_pool::<Unserializable>();
    assert_eq!(pool.new_json().msgsize(), 0);
    let value = pool.new_json_with(Box::new(Unserializable));
    assert!(value.marshal_msg(Vec::new()).unwrap_err().to_string().contains("cannot be written"));
}

pub(super) fn assert_array_builds_and_encodes(of: &Arc<ArrayOf<MSS>>) -> Vec<u8> {
    let mut array = of.new();
    assert_eq!(array.msgsize(), 1);
    assert_eq!(array.marshal_msg(Vec::new()).unwrap(), vec![0xc0]);
    assert!(array.value().is_empty());
    array.append(vec![new_mss_with(map(&[("a", "1")]))]).append(vec![new_mss_with(map(&[("b", "2")]))]);
    assert_eq!(array.value().len(), 2);
    let wire = array.marshal_msg(Vec::new()).unwrap();
    assert!(array.msgsize() >= 5);
    wire
}

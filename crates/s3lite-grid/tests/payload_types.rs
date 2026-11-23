//! The payload containers of the grid (`MSS`, `Bytes`, `URLValues`, `JSON<T>`, `Array<T>`, `NoPayload`) and the serde
//! helpers: the values they hold, what they write and what they refuse to read.
use s3lite_grid::internal::grid::{
    Array, ArrayOf, Bytes, JSON, JSONPool, MSS, NoPayload, Receiver, Recycler, Sender, URLValues,
    new_array_of, new_bytes, new_bytes_with, new_bytes_with_copy_of, new_json_pool, new_mss,
    new_mss_with, new_no_payload, new_url_values, new_url_values_with, rt_serde_marshal,
    rt_serde_size, rt_serde_unmarshal,
};
use s3lite_grid::internal::grid::handlers::RoundTripper;
use base64::Engine as _;
use s3lite_urlkit::escape::s3_escape as url_QueryEscape;
use s3lite_urlkit::values::Values as url_Values;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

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

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Document {
    name: String,
    count: u32,
}

fn assert_json_value_holds_and_writes(pool: &Arc<JSONPool<Document>>) -> (JSON<Document>, Vec<u8>) {
    let mut value = pool.new_json();
    assert_eq!(value.value_or_zero(), Document::default());
    value.value().name = "doc".to_string();
    value.value().count = 3;
    assert_eq!(value.value_or_zero(), Document { name: "doc".into(), count: 3 });
    let wire = value.marshal_msg(Vec::new()).unwrap();
    assert!(value.msgsize() > 0);
    // the JSON text with the newline Go's Encoder appends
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
fn recycles_through_the_trait<T: RoundTripper>() {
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

struct Unserializable;

impl Default for Unserializable {
    fn default() -> Self {
        Unserializable
    }
}

impl Serialize for Unserializable {
    fn serialize<S: serde::Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("cannot be written"))
    }
}

impl<'de> Deserialize<'de> for Unserializable {
    fn deserialize<D: serde::Deserializer<'de>>(_deserializer: D) -> Result<Self, D::Error> {
        Ok(Unserializable)
    }
}

impl Clone for Unserializable {
    fn clone(&self) -> Self {
        Unserializable
    }
}

#[test]
fn a_json_value_that_cannot_be_written_is_an_error_and_its_pool_expects_no_bytes() {
    let pool = new_json_pool::<Unserializable>();
    assert_eq!(pool.new_json().msgsize(), 0);
    let value = pool.new_json_with(Box::new(Unserializable));
    assert!(value.marshal_msg(Vec::new()).unwrap_err().to_string().contains("cannot be written"));
}

fn assert_array_builds_and_encodes(of: &Arc<ArrayOf<MSS>>) -> Vec<u8> {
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

fn assert_array_reads_into_fresh_and_filled(of: &Arc<ArrayOf<MSS>>, wire: &[u8]) {
    let mut back = of.new();
    assert!(back.unmarshal_msg(wire).unwrap().is_empty());
    assert_eq!(back.val.as_ref().unwrap().len(), 2);
    // into an array that holds elements already
    assert!(back.unmarshal_msg(wire).unwrap().is_empty());
    assert_eq!(back.val.as_ref().unwrap()[1].get_value("b"), "2");
    back.recycle();
    assert!(back.val.is_none());
    back.recycle();
    let mut appended = of.new();
    appended.append(vec![new_mss()]);
    assert_eq!(appended.val.as_ref().unwrap().len(), 1);
}

fn assert_array_reads_nil_and_sets(of: &Arc<ArrayOf<MSS>>) {
    let nil = [0xc0u8];
    let mut target = of.new_with(vec![new_mss()]);
    assert!(target.unmarshal_msg(&nil).unwrap().is_empty());
    assert!(target.val.is_none());
    target.set(Some(vec![]));
    assert_eq!(target.msgsize(), 5);
    target.set(None);
}

fn assert_array_refuses_broken_input(of: &Arc<ArrayOf<MSS>>) {
    let mut broken = of.new();
    assert!(broken.unmarshal_msg(&[]).is_err());
    assert!(broken.unmarshal_msg(&[0x92, 0x80]).is_err());
    assert!(broken.unmarshal_msg(&[0xdd, 0xff, 0xff, 0xff, 0xff]).is_err());
    let mut default_array: Array<MSS> = Array::default();
    assert!(default_array.value().is_empty());
    recycles_through_the_trait::<Array<MSS>>();
}

#[test]
fn arrays_hold_round_tripper_elements_and_round_trip_with_nil() {
    let of = new_array_of(new_mss);
    let wire = assert_array_builds_and_encodes(&of);
    assert_array_reads_into_fresh_and_filled(&of, &wire);
    assert_array_reads_nil_and_sets(&of);
    assert_array_refuses_broken_input(&of);
}

#[test]
fn no_payload_writes_and_reads_nothing() {
    let nothing = new_no_payload();
    assert_eq!((nothing.msgsize(), nothing.marshal_msg(vec![9]).unwrap()), (0, vec![9]));
    let mut target = NoPayload {};
    assert_eq!(target.unmarshal_msg(&[1, 2]).unwrap(), &[1, 2]);
    target.recycle();
    recycles_through_the_trait::<NoPayload>();
    recycles_through_the_trait::<MSS>();
    recycles_through_the_trait::<Bytes>();
    recycles_through_the_trait::<URLValues>();
}

fn assert_serde_document_round_trips() {
    let document = Document { name: "n".into(), count: 2 };
    let wire = rt_serde_marshal(&document, vec![0xee]).unwrap();
    assert_eq!(wire[0], 0xee);
    assert_eq!(rt_serde_size(&document), wire.len() - 1);
    let mut back = Document::default();
    let mut tail = wire[1..].to_vec();
    tail.push(0x01);
    assert_eq!(rt_serde_unmarshal(&mut back, &tail).unwrap(), &[0x01]);
    assert_eq!(back, document);
    assert!(rt_serde_unmarshal(&mut back, &[0xc1]).is_err());
    assert_eq!(rt_serde_size(&Unserializable), 0);
    assert!(rt_serde_marshal(&Unserializable, vec![]).is_err());
}

fn assert_string_map_round_trips() {
    let mut counts: HashMap<String, u32> = HashMap::from([("a".to_string(), 1)]);
    let wire = RoundTripper::marshal_msg(&counts, Vec::new()).unwrap();
    assert_eq!(RoundTripper::msgsize(&counts), wire.len());
    let mut back: HashMap<String, u32> = HashMap::new();
    assert!(RoundTripper::unmarshal_msg(&mut back, &wire).unwrap().is_empty());
    assert_eq!(back, counts);
    counts.clear();
    assert!(RoundTripper::unmarshal_msg(&mut counts, &[0xc1]).is_err());
}

#[test]
fn serde_payloads_and_maps_round_trip_and_report_bad_input() {
    assert_serde_document_round_trips();
    assert_string_map_round_trips();
}

#[test]
fn the_bandwidth_report_is_an_empty_map_whatever_it_holds_and_skips_what_it_reads() {
    use s3lite_kernel::internal::bucket::bandwidth::BucketBandwidthReport;
    let report = BucketBandwidthReport::default();
    assert_eq!(RoundTripper::marshal_msg(&report, Vec::new()).unwrap(), vec![0x80]);
    assert_eq!(RoundTripper::msgsize(&report), 1);
    let mut target = BucketBandwidthReport::default();
    assert!(RoundTripper::unmarshal_msg(&mut target, &[0x80]).unwrap().is_empty());
    // one entry (key, value) of nested values is skipped
    let wire = [0x81, 0x92, 0xa1, b'a', 0x01, 0x83, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06];
    assert!(RoundTripper::unmarshal_msg(&mut target, &wire).unwrap().is_empty());
    assert!(RoundTripper::unmarshal_msg(&mut target, &[0x81, 0x01]).is_err());
    assert!(RoundTripper::unmarshal_msg(&mut target, &[]).is_err());
}

#[test]
fn url_query_escape_is_the_s3_escape() {
    assert_eq!(url_QueryEscape("a b/c+d&e=é"), "a+b%2Fc%2Bd%26e%3D%C3%A9");
    let values = url_Values(HashMap::from([("k".to_string(), vec!["v 1".to_string()])]));
    assert_eq!(values.encode_value(), "k=v+1");
}

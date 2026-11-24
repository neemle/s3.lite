use crate::internal::grid::*;
use std::collections::HashMap;
use std::sync::Arc;
use crate::payload_types_tests::assert_round::{assert_array_builds_and_encodes, recycles_through_the_trait};
use crate::payload_types_tests::document::Document;
use crate::payload_types_tests::unserializable::Unserializable;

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

use crate::decode_errors_tests::assert_short::assert_short_at_every_cut_with;
use crate as msgp;
use crate::decode_errors_tests::constants::{SHORT, SKIPPABLE_OBJECTS};
use crate::decode_errors_tests::assert_short::message;

#[test]
fn strings_are_text_or_empty_when_the_bytes_are_not_utf8() {
    assert_eq!(msgp::unsafe_string(b"abc"), "abc");
    assert_eq!(msgp::unsafe_string(&[0xff, 0xfe]), "");
    assert!(msgp::is_nil(&[0xc0, 1]));
    assert!(!msgp::is_nil(&[0x00]));
    assert!(!msgp::is_nil(&[]));
}

#[test]
fn a_string_map_reads_back_and_a_cut_map_is_an_error() {
    let map = std::collections::HashMap::from([("k".to_string(), "v".to_string())]);
    let encoded = msgp::append_map_str_str(Vec::new(), &map);
    assert_short_at_every_cut!(&encoded, msgp::read_map_str_str_bytes);
    assert_eq!(msgp::read_map_str_str_bytes(&encoded).unwrap().0, map);
    // the header passes (two bytes per entry are there), the key does not fit
    assert_eq!(message(msgp::read_map_str_str_bytes(&[0x81, 0xa5, b'a', b'b'])), SHORT);
}

fn nested_arrays(depth: usize) -> Vec<u8> {
    let mut bytes = vec![0x91; depth];
    bytes.push(0xc0);
    bytes
}

fn assert_skips_exactly_one_object(object: &[u8]) {
    let mut with_tail = object.to_vec();
    with_tail.push(0xff);
    assert_eq!(msgp::skip(&with_tail).unwrap(), &[0xff], "{object:02x?}");
    assert_short_at_every_cut!(object, msgp::skip);
}

#[test]
fn skip_steps_over_every_family_and_stops_at_the_end_of_the_object() {
    for object in SKIPPABLE_OBJECTS {
        assert_skips_exactly_one_object(object);
    }
}

#[test]
fn skip_refuses_unknown_markers_and_nesting_beyond_the_limit() {
    assert_eq!(message(msgp::skip(&[0xc1])), "msgp: unknown prefix byte 0xc1");
    assert_eq!(message(msgp::skip(&[])), SHORT);
    assert!(msgp::skip(&nested_arrays(1000)).unwrap().is_empty());
    let error = msgp::skip(&nested_arrays(1001)).unwrap_err();
    assert_eq!(error.to_string(), "msgp: recursion limit reached");
}

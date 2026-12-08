//! The value semantics the generated codecs rely on: the reference strings that are arbitrary bytes, nil versus empty,
//! the decode guard that keeps a damaged input from taking the process down, error context paths and element defaults.
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

const ESCAPE: char = '\u{FDD0}';

#[test]
fn valid_text_passes_through_and_invalid_bytes_are_escaped_and_restored() {
    assert_eq!(msgp::wire_string_from_bytes("h\u{e9}llo".as_bytes()), "h\u{e9}llo");
    assert!(matches!(msgp::wire_string_to_bytes("h\u{e9}llo"), std::borrow::Cow::Borrowed(_)));
    // 0xff, a lone continuation byte, an overlong lead cut off by the end of the input
    let cases: &[&[u8]] = &[&[0xff], b"a\xffb", b"a\x80", &[0xe2, 0x82], b"ok\xe2\x82", &[0xff, 0xfe, 0x41, 0xc3, 0xa9]];
    for bytes in cases {
        let text = msgp::wire_string_from_bytes(bytes);
        assert!(text.contains(ESCAPE), "{bytes:02x?} is escaped");
        assert_eq!(msgp::wire_string_to_bytes(&text), *bytes, "{bytes:02x?} round-trips");
    }
    assert_eq!(msgp::wire_string_from_bytes(&[0xff]), format!("{ESCAPE}\u{F7FF}"));
    assert_eq!(msgp::wire_string_from_bytes(&[0x80]), format!("{ESCAPE}\u{F780}"));
    // a lead byte of a longer sequence, then ASCII: one invalid byte, the rest is text
    assert_eq!(msgp::wire_string_from_bytes(b"\xe2ab"), format!("{ESCAPE}\u{F7E2}ab"));
}

#[test]
fn a_genuine_escape_character_is_doubled_and_restored() {
    let text = format!("a{ESCAPE}b");
    let doubled = msgp::wire_string_from_bytes(text.as_bytes());
    assert_eq!(doubled, format!("a{ESCAPE}{ESCAPE}b"));
    assert_eq!(msgp::wire_string_to_bytes(&doubled), text.as_bytes());
    // mixed with invalid bytes
    let mixed = [text.as_bytes(), &[0xffu8][..]].concat();
    let encoded = msgp::wire_string_from_bytes(&mixed);
    assert_eq!(msgp::wire_string_to_bytes(&encoded), mixed);
}

#[test]
fn an_escape_character_that_pairs_with_nothing_stays_a_character() {
    // not made by wire_string_from_bytes: lone at the end, before text, before a private-use character outside U+F780..
    for text in [format!("x{ESCAPE}"), format!("{ESCAPE}a"), format!("{ESCAPE}\u{F700}")] {
        assert_eq!(msgp::wire_string_to_bytes(&text), text.as_bytes(), "{text:?}");
    }
}

#[test]
fn strings_with_invalid_bytes_survive_a_msgp_round_trip() {
    let raw = [0xa4, b'a', 0xff, 0xfe, b'b'];
    let (text, rest) = msgp::read_string_bytes(&raw).unwrap();
    assert!(rest.is_empty());
    assert_eq!(msgp::append_string(Vec::new(), &text), raw);
}

#[test]
fn a_zero_time_is_year_one_not_the_unix_epoch() {
    assert!(msgp::time_is_wire_zero(&Timestamp::default()));
    assert!(!msgp::time_is_wire_zero(&Timestamp::from_secs_nanos(0, 0)));
}

#[test]
fn the_decode_guard_returns_the_result_and_turns_a_panic_into_an_error() {
    // one call site, so the guard has one instantiation that sees all three outcomes
    let guarded = |outcome: u8| {
        msgp::decode_guard("meta", move || -> anyhow::Result<u8> {
            match outcome {
                0 => Ok(7),
                1 => anyhow::bail!("bad input"),
                _ => panic!("index out of range"),
            }
        })
    };
    assert_eq!(guarded(0).unwrap(), 7);
    assert_eq!(guarded(1).unwrap_err().to_string(), "bad input");
    assert_eq!(guarded(2).unwrap_err().to_string(), "meta: decoder failed on malformed input");
}

#[test]
fn error_context_collects_the_field_path_outermost_first() {
    let cause = anyhow::anyhow!("boom");
    assert_eq!(msgp::wrap_error(cause, &[]).to_string(), "boom", "no context leaves the error alone");

    let inner = msgp::wrap(Err::<(), _>(anyhow::anyhow!("boom")), &["Size"]).unwrap_err();
    assert_eq!(inner.to_string(), "boom at Size");
    let outer = msgp::wrap(Err::<(), _>(inner), &["Object", "Meta"]).unwrap_err();
    assert_eq!(outer.to_string(), "boom at Object/Meta/Size");
    let chain: Vec<String> = outer.chain().map(ToString::to_string).collect();
    assert_eq!(chain, ["boom at Object/Meta/Size", "boom"], "the wrapped error is the source of the context");
    msgp::wrap(Ok(()), &["Size"]).unwrap();
}

fn assert_mutable_access_makes_a_nilable_non_nil() {
    let mut value: msgp::Nilable<Vec<u8>> = Default::default();
    assert!(value.is_nil() && value.is_empty());
    value.push(1);
    assert!(!value.is_nil(), "mutable access makes it non-nil");
    assert_eq!(value.into_inner(), vec![1]);
}

fn assert_nil_and_made_nilables_compare_equal() {
    assert!(msgp::Nilable::<Vec<u8>>::nil().is_nil());
    assert!(!msgp::Nilable::<Vec<u8>>::make().is_nil());
    assert_eq!(msgp::Nilable::<Vec<u8>>::nil(), msgp::Nilable::<Vec<u8>>::make());
    let wrapped: msgp::Nilable<Vec<u8>> = vec![9].into();
    assert!(!wrapped.is_nil());
    assert_eq!(*wrapped, vec![9]);
    assert_eq!(wrapped, msgp::Nilable::new(vec![9]));
    assert_ne!(wrapped, msgp::Nilable::nil());
}

#[test]
fn nilable_tells_nil_from_empty_and_ignores_it_in_comparisons() {
    assert_mutable_access_makes_a_nilable_non_nil();
    assert_nil_and_made_nilables_compare_equal();
}

#[test]
fn element_defaults_build_a_fresh_element_of_the_destination_type() {
    assert_eq!(msgp::opt_default(&Some(5u32)), 0);
    assert_eq!(msgp::opt_box_default(&Some(Box::new(String::from("x")))), "");
    assert_eq!(msgp::opt_arc_default(&Some(Arc::new(vec![1u8]))), Vec::<u8>::new());
    assert_eq!(msgp::vec_default(&vec![1i64]), 0);

    use msgp::{KeyDefault, ValDefault};
    let hash_map: HashMap<String, u8> = HashMap::new();
    assert_eq!((hash_map.key_default(), hash_map.val_default()), (String::new(), 0));
    let btree_map: BTreeMap<u16, String> = BTreeMap::new();
    assert_eq!((btree_map.key_default(), btree_map.val_default()), (0, String::new()));
    let index_map: indexmap::IndexMap<String, bool> = indexmap::IndexMap::new();
    assert_eq!((index_map.key_default(), index_map.val_default()), (String::new(), false));
    assert_eq!(HashSet::<i8>::new().key_default(), 0);
    assert_eq!(BTreeSet::<String>::new().key_default(), "");
}

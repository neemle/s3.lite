//! Wrapping a `hash::Reader` in another one merges the references instead of hashing twice.
use super::common::*;
use s3lite_hash::internal::hash::*;
use std::io::Read;

fn inner(data: &[u8], size: i64, md5: &str, sha: &str) -> Box<dyn AnyReader> {
    Box::new(new_reader(&ctx(), src(data), Options { size, md5_hex: md5.to_string(), sha256_hex: sha.to_string(), actual_size: size, ..Default::default() }).unwrap())
}

#[test]
fn nesting_keeps_one_reader_and_both_references_are_checked() {
    let outer = new_reader(&ctx(), inner(DIGITS, 9, DIGITS_MD5, ""), Options { size: 9, md5_hex: DIGITS_MD5.to_string(), actual_size: 9, ..Default::default() }).unwrap();
    let mut outer = outer;
    assert_eq!(read_all(&mut outer).unwrap(), DIGITS);
    assert_eq!(outer.e_tag().string(), DIGITS_MD5);
}

#[test]
fn conflicting_md5_references_are_refused() {
    let error = new_reader(&ctx(), inner(DIGITS, 9, DIGITS_MD5, ""), Options { size: 9, md5_hex: HELLO_MD5.to_string(), actual_size: 9, ..Default::default() }).map(|_| ()).unwrap_err();
    let bad = s3lite_errkit::find::<_, BadDigest>(&error).expect("BadDigest");
    assert_eq!((bad.expected_md5.as_str(), bad.calculated_md5.as_str()), (DIGITS_MD5, HELLO_MD5));
}

#[test]
fn conflicting_sha256_references_are_refused() {
    let error = new_reader(&ctx(), inner(b"abc", 3, "", ABC_SHA256), Options { size: 3, sha256_hex: EMPTY_SHA256.to_string(), actual_size: 3, ..Default::default() }).map(|_| ()).unwrap_err();
    assert!(s3lite_errkit::find::<_, SHA256Mismatch>(&error).is_some());
}

#[test]
fn conflicting_sizes_are_refused() {
    let error = new_reader(&ctx(), inner(DIGITS, 9, "", ""), Options { size: 8, actual_size: 8, ..Default::default() }).map(|_| ()).unwrap_err();
    let m = s3lite_errkit::find::<_, SizeMismatch>(&error).expect("SizeMismatch");
    assert_eq!((m.want, m.got), (9, 8));
}

#[test]
fn an_unknown_inner_size_adopts_the_outer_one() {
    let mut r = new_reader(&ctx(), inner(DIGITS, -1, "", ""), Options { size: 9, actual_size: 9, ..Default::default() }).unwrap();
    assert_eq!((r.size(), r.actual_size()), (9, 9));
    assert_eq!(read_all(&mut r).unwrap(), DIGITS);
    assert_eq!(r.e_tag().string(), DIGITS_MD5);
}

#[test]
fn an_unknown_inner_size_still_enforces_the_outer_limit() {
    let mut r = new_reader(&ctx(), inner(DIGITS, -1, "", ""), Options { size: 4, actual_size: 4, ..Default::default() }).unwrap();
    assert!(read_all(&mut r).is_err(), "9 bytes behind a limit of 4");
}

#[test]
fn a_reader_that_was_already_read_cannot_be_wrapped() {
    let mut first = new_reader(&ctx(), src(DIGITS), Options { size: 9, actual_size: 9, ..Default::default() }).unwrap();
    let mut one = [0u8; 1];
    assert_eq!(first.read(&mut one).unwrap(), 1);
    let error = new_reader(&ctx(), Box::new(first), Options { size: 9, actual_size: 9, ..Default::default() }).map(|_| ()).unwrap_err();
    assert!(error.to_string().contains("already read"), "{error}");
}

#[test]
fn a_nil_reader_pointer_is_a_panic_with_a_clear_message() {
    use std::sync::Arc;
    let none: Option<Arc<Reader>> = None;
    let message = s3lite_testkit::catch_panic(|| none.size()).expect_err("nil hash.Reader");
    assert!(message.contains("nil hash.Reader"), "{message}");
    let some = Some(Arc::new(new_reader(&ctx(), src(DIGITS), Options { size: 9, actual_size: 7, ..Default::default() }).unwrap()));
    assert_eq!((some.size(), some.actual_size()), (9, 7));
    let mut shared = some.clone_reader();
    assert_eq!(read_all(&mut shared).unwrap(), DIGITS);
}

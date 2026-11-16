//! Wrapping a `hash::Reader` in another one merges the references instead of hashing twice.
use super::common::*;
use s3lite_hash::internal::hash::*;
use std::io::Read;

fn inner(data: &[u8], size: i64, md5: &str, sha: &str) -> Box<dyn AnyReader> {
    Box::new(NewReader(&ctx(), src(data), size, md5, sha, size).unwrap())
}

#[test]
fn nesting_keeps_one_reader_and_both_references_are_checked() {
    let outer = NewReader(&ctx(), inner(DIGITS, 9, DIGITS_MD5, ""), 9, DIGITS_MD5, "", 9).unwrap();
    let mut outer = outer;
    assert_eq!(read_all(&mut outer).unwrap(), DIGITS);
    assert_eq!(outer.ETag().String(), DIGITS_MD5);
}

#[test]
fn conflicting_md5_references_are_refused() {
    let err = NewReader(&ctx(), inner(DIGITS, 9, DIGITS_MD5, ""), 9, HELLO_MD5, "", 9).map(|_| ()).unwrap_err();
    let bad = s3lite_errkit::find::<_, BadDigest>(&err).expect("BadDigest");
    assert_eq!((bad.ExpectedMD5.as_str(), bad.CalculatedMD5.as_str()), (DIGITS_MD5, HELLO_MD5));
}

#[test]
fn conflicting_sha256_references_are_refused() {
    let err = NewReader(&ctx(), inner(b"abc", 3, "", ABC_SHA256), 3, "", EMPTY_SHA256, 3).map(|_| ()).unwrap_err();
    assert!(s3lite_errkit::find::<_, SHA256Mismatch>(&err).is_some());
}

#[test]
fn conflicting_sizes_are_refused() {
    let err = NewReader(&ctx(), inner(DIGITS, 9, "", ""), 8, "", "", 8).map(|_| ()).unwrap_err();
    let m = s3lite_errkit::find::<_, SizeMismatch>(&err).expect("SizeMismatch");
    assert_eq!((m.Want, m.Got), (9, 8));
}

#[test]
fn an_unknown_inner_size_adopts_the_outer_one() {
    let mut r = NewReader(&ctx(), inner(DIGITS, -1, "", ""), 9, "", "", 9).unwrap();
    assert_eq!((r.Size(), r.ActualSize()), (9, 9));
    assert_eq!(read_all(&mut r).unwrap(), DIGITS);
    assert_eq!(r.ETag().String(), DIGITS_MD5);
}

#[test]
fn an_unknown_inner_size_still_enforces_the_outer_limit() {
    let mut r = NewReader(&ctx(), inner(DIGITS, -1, "", ""), 4, "", "", 4).unwrap();
    assert!(read_all(&mut r).is_err(), "9 bytes behind a limit of 4");
}

#[test]
fn a_reader_that_was_already_read_cannot_be_wrapped() {
    let mut first = NewReader(&ctx(), src(DIGITS), 9, "", "", 9).unwrap();
    let mut one = [0u8; 1];
    assert_eq!(first.read(&mut one).unwrap(), 1);
    let err = NewReader(&ctx(), Box::new(first), 9, "", "", 9).map(|_| ()).unwrap_err();
    assert!(err.to_string().contains("already read"), "{err}");
}

#[test]
fn a_nil_reader_pointer_is_a_panic_with_a_clear_message() {
    use std::sync::Arc;
    let none: Option<Arc<Reader>> = None;
    let msg = s3lite_testkit::catch_panic(|| none.Size()).expect_err("nil hash.Reader");
    assert!(msg.contains("nil hash.Reader"), "{msg}");
    let some = Some(Arc::new(NewReader(&ctx(), src(DIGITS), 9, "", "", 7).unwrap()));
    assert_eq!((some.Size(), some.ActualSize()), (9, 7));
    let mut shared = some.clone_reader();
    assert_eq!(read_all(&mut shared).unwrap(), DIGITS);
}

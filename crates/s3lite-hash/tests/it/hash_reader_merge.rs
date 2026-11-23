//! Wrapping a `hash::Reader` in another one merges the references instead of hashing twice.
use crate::common::{ABC_SHA256, DIGITS, DIGITS_MD5, EMPTY_SHA256, HELLO_MD5, cause, ctx, read_all, src};
use s3lite_hash::internal::hash::{AnyReader, PlainReader};
use s3lite_hash::internal::hash::{
    BadDigest, EtagReader, Options, Reader, ReaderPtr, SHA256Mismatch, SizeMismatch, SyncAdapter,
    new_reader, reader,
};
use std::sync::Arc;
use base64::Engine as _;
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
    let found = s3lite_errkit::find::<_, SizeMismatch>(&error).expect("SizeMismatch");
    assert_eq!((found.want, found.got), (9, 8));
}

#[test]
fn an_unknown_inner_size_adopts_the_outer_one() {
    let mut reader = new_reader(&ctx(), inner(DIGITS, -1, "", ""), Options { size: 9, actual_size: 9, ..Default::default() }).unwrap();
    assert_eq!((reader.size(), reader.actual_size()), (9, 9));
    assert_eq!(read_all(&mut reader).unwrap(), DIGITS);
    assert_eq!(reader.e_tag().string(), DIGITS_MD5);
}

#[test]
fn an_unknown_inner_size_still_enforces_the_outer_limit() {
    let mut reader = new_reader(&ctx(), inner(DIGITS, -1, "", ""), Options { size: 4, actual_size: 4, ..Default::default() }).unwrap();
    assert!(read_all(&mut reader).is_err(), "9 bytes behind a limit of 4");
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

const ABC_MD5: &str = "900150983cd24fb0d6963f7d28e17f72";

#[test]
fn references_given_once_or_twice_equal_merge_cleanly() {
    let references = [("", ""), (ABC_MD5, ""), ("", ABC_MD5), (ABC_MD5, ABC_MD5)];
    for (inner_md5, outer_md5) in references {
        for (inner_sha, outer_sha) in [("", ""), (ABC_SHA256, ""), ("", ABC_SHA256), (ABC_SHA256, ABC_SHA256)] {
            let mut outer = new_reader(
                &ctx(),
                inner(b"abc", 3, inner_md5, inner_sha),
                Options { size: 3, actual_size: 3, md5_hex: outer_md5.to_string(), sha256_hex: outer_sha.to_string(), ..Default::default() },
            )
            .unwrap();
            assert_eq!(read_all(&mut outer).unwrap(), b"abc", "md5 {inner_md5:?}/{outer_md5:?}, sha256 {inner_sha:?}/{outer_sha:?}");
            assert_eq!(outer.e_tag().string(), ABC_MD5);
        }
    }
}

#[test]
fn sizes_known_on_one_side_only_are_compatible() {
    for (inner_size, outer_size) in [(3, -1), (-1, -1), (3, 3)] {
        let mut outer = new_reader(&ctx(), inner(b"abc", inner_size, "", ""), Options { size: outer_size, actual_size: outer_size, ..Default::default() }).unwrap();
        assert_eq!(read_all(&mut outer).unwrap(), b"abc", "sizes {inner_size}/{outer_size}");
    }
    let outer = new_reader(&ctx(), inner(b"abc", 3, "", ""), Options { size: 3, actual_size: 5, ..Default::default() }).unwrap();
    assert_eq!((outer.size(), outer.actual_size()), (3, 3), "an actual size the inner reader knows stays");
    let outer = new_reader(&ctx(), inner(b"abc", 3, "", ""), Options { size: 3, actual_size: -1, ..Default::default() }).unwrap();
    assert_eq!(outer.actual_size(), 3);
}

/// A source that is its own tagger: the MD5 reader of the etag module.
fn tagged(data: &[u8]) -> Box<dyn AnyReader> {
    let source = Box::new(std::io::Cursor::new(data.to_vec()));
    Box::new(EtagReader(s3lite_hash::internal::etag::new_reader(ctx().to_token(), source, s3lite_hash::internal::etag::ETag(Vec::new()), &[])))
}

#[test]
fn a_source_that_computes_the_etag_is_not_hashed_twice() {
    let mut sized = new_reader(&ctx(), tagged(DIGITS), Options { size: 9, actual_size: 9, ..Default::default() }).unwrap();
    assert_eq!(read_all(&mut sized).unwrap(), DIGITS);
    assert_eq!(sized.e_tag().string(), DIGITS_MD5, "the source's own etag is reported");

    let mut capped = new_reader(&ctx(), tagged(DIGITS), Options { size: 4, actual_size: 4, ..Default::default() }).unwrap();
    assert!(read_all(&mut capped).is_err(), "the declared size still limits the stream");

    let mut unsized_source = new_reader(&ctx(), tagged(DIGITS), Options { size: -1, actual_size: -1, ..Default::default() }).unwrap();
    assert_eq!(read_all(&mut unsized_source).unwrap(), DIGITS);
    assert_eq!(unsized_source.e_tag().string(), DIGITS_MD5);
}

#[test]
fn without_md5_an_unsized_source_is_read_as_it_is() {
    let options = Options { size: -1, actual_size: -1, disable_md5: true, ..Default::default() };
    let mut reader = new_reader(&ctx(), src(DIGITS), options).unwrap();
    assert_eq!(read_all(&mut reader).unwrap(), DIGITS);
    assert!(reader.e_tag().0.is_empty());
}

#[test]
fn a_sha256_reference_added_while_merging_is_verified() {
    let mut outer = new_reader(&ctx(), inner(b"abc", 3, "", ""), Options { size: 3, actual_size: 3, sha256_hex: EMPTY_SHA256.to_string(), ..Default::default() }).unwrap();
    let error = read_all(&mut outer).expect_err("the reference belongs to other content");
    assert!(cause::<SHA256Mismatch>(&error).is_some(), "{error}");
}

#[test]
fn a_sha256_reference_of_the_inner_reader_survives_an_outer_one_without_references() {
    let mut outer = new_reader(&ctx(), inner(b"abc", 3, "", EMPTY_SHA256), Options { size: 3, actual_size: 3, ..Default::default() }).unwrap();
    let error = read_all(&mut outer).expect_err("the inner reference still counts");
    let mismatch = cause::<SHA256Mismatch>(&error).expect("SHA256Mismatch");
    assert_eq!(mismatch.expected_sha256, EMPTY_SHA256);
}

#[test]
fn an_async_source_is_read_through_the_sync_adapter() {
    let source = Box::new(PlainReader(Box::new(SyncAdapter(std::io::Cursor::new(DIGITS.to_vec())))));
    let mut reader = new_reader(&ctx(), source, Options { size: 9, actual_size: 9, ..Default::default() }).unwrap();
    assert_eq!(read_all(&mut reader).unwrap(), DIGITS);
    assert_eq!(reader.e_tag().string(), DIGITS_MD5);
}

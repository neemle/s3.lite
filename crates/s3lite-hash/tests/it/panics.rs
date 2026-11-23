//! Panic paths: documented panics on malformed input and panicking sources.
use crate::common::{DIGITS, DIGITS_MD5, ctx, read_all};
use s3lite_hash::internal::hash::AnyReader;
use s3lite_hash::internal::etag::ETag;
use s3lite_hash::internal::hash::{CHECKSUM_NONE, Checksum, Options, checksum, new_reader, reader};
use base64::Engine as _;
use s3lite_testkit::catch_panic;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[test]
fn parts_of_a_malformed_multipart_etag_panics_with_the_parse_error() {
    let mut raw = hex::decode(DIGITS_MD5).unwrap();
    raw.extend_from_slice(b"-x");
    let e_tag = ETag(raw);
    assert!(e_tag.is_multipart(), "the shape looks multipart, the suffix is not a number");
    let message = catch_panic(|| e_tag.parts()).expect_err("documented: Parts may panic on invalid multipart etags");
    assert!(message.contains("invalid digit"), "{message}");
}

#[test]
fn matching_a_checksum_without_an_algorithm_panics_instead_of_passing() {
    let checksum = Checksum { type_: CHECKSUM_NONE, encoded: "AAAA".into(), ..Default::default() };
    let message = catch_panic(|| checksum.matches(b"x", 0).is_ok()).expect_err("no hasher for the type");
    assert!(message.contains("nil hasher"), "{message}");
}

struct PanicsOnce {
    armed: Arc<AtomicBool>,
    data: std::io::Cursor<Vec<u8>>,
}

impl Read for PanicsOnce {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.armed.swap(false, Ordering::SeqCst) {
            panic!("source exploded");
        }
        self.data.read(buf)
    }
}
impl AnyReader for PanicsOnce {}

#[test]
fn a_panicking_source_unwinds_to_the_caller_and_leaves_the_reader_usable() {
    let armed = Arc::new(AtomicBool::new(true));
    let source = PanicsOnce { armed: armed.clone(), data: std::io::Cursor::new(DIGITS.to_vec()) };
    let reader = new_reader(&ctx(), Box::new(source), Options { size: 9, actual_size: 9, ..Default::default() }).unwrap();
    let message = catch_panic(|| read_all(&mut &reader)).expect_err("the source panicked");
    assert!(message.contains("source exploded"), "{message}");
    assert!(!armed.load(Ordering::SeqCst));
    assert_eq!(read_all(&mut &reader).unwrap(), DIGITS, "no lock stayed poisoned or held");
    assert_eq!(reader.e_tag().string(), DIGITS_MD5);
}

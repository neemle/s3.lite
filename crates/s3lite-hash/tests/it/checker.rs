//! `hash::Checker`: verifies a digest over a length-limited reader.
use super::common::*;
use s3lite_hash::internal::hash::{Closer, new_checker, ReadCloser, ERR_INVALID_CHECKSUM};
use std::io::{Cursor, Read};
use std::sync::{Arc, Mutex};

struct Source {
    data: Cursor<Vec<u8>>,
    closed: Arc<Mutex<u32>>,
    fail_close: bool,
}

impl Read for Source {
    fn read(&mut self, p: &mut [u8]) -> std::io::Result<usize> {
        self.data.read(p)
    }
}

impl Closer for Source {
    fn close(&mut self) -> anyhow::Result<()> {
        *self.closed.lock().unwrap() += 1;
        if self.fail_close {
            anyhow::bail!("close failed");
        }
        Ok(())
    }
}

fn checker(data: &[u8], want_hex: &str, length: i64, fail_close: bool) -> (s3lite_hash::internal::hash::Checker, Arc<Mutex<u32>>) {
    use md5::Digest;
    let closed = Arc::new(Mutex::new(0));
    let rc: Box<dyn ReadCloser> = Box::new(Source { data: Cursor::new(data.to_vec()), closed: closed.clone(), fail_close });
    let want = hex::decode(want_hex).unwrap();
    (new_checker(rc, Box::new(md5::Md5::new()), want, length), closed)
}

#[test]
fn verifies_the_digest_at_end_of_stream() {
    let (mut c, closed) = checker(DIGITS, DIGITS_MD5, 9, false);
    assert_eq!(read_all(&mut c).unwrap(), DIGITS);
    c.close().unwrap();
    assert_eq!(*closed.lock().unwrap(), 1, "Close reaches the upstream closer once");
}

#[test]
fn digest_mismatch_fails_the_read_at_eof() {
    let (mut c, _) = checker(DIGITS, HELLO_MD5, 9, false);
    let error = read_all(&mut c).expect_err("wrong digest");
    assert!(cause::<s3lite_hash::internal::hash::InvalidChecksumError>(&error).is_some(), "{error}");
    assert_eq!(error.to_string(), ERR_INVALID_CHECKSUM.to_string());
}

#[test]
fn truncated_stream_fails_the_digest() {
    let (mut c, _) = checker(&DIGITS[..5], DIGITS_MD5, 9, false);
    assert!(read_all(&mut c).is_err(), "5 of 9 bytes cannot hash to the expected digest");
}

#[test]
fn close_without_reading_reports_the_digest_mismatch() {
    let (mut c, closed) = checker(DIGITS, DIGITS_MD5, 9, false);
    let error = c.close().expect_err("nothing was read, the empty digest differs");
    assert!(s3lite_errkit::find::<_, s3lite_hash::internal::hash::InvalidChecksumError>(&error).is_some());
    assert_eq!(*closed.lock().unwrap(), 1);
}

#[test]
fn close_error_of_the_upstream_wins() {
    let (mut c, _) = checker(b"", EMPTY_MD5, 0, true);
    assert_eq!(c.close().unwrap_err().to_string(), "close failed");
}

#[test]
fn empty_content_matches_the_empty_digest() {
    let (mut c, _) = checker(b"", EMPTY_MD5, 0, false);
    assert!(read_all(&mut c).unwrap().is_empty());
    c.close().unwrap();
}

#[test]
fn reading_past_the_declared_length_is_an_overread() {
    let (mut c, _) = checker(DIGITS, DIGITS_MD5, 4, false);
    let error = read_all(&mut c).expect_err("9 bytes behind a limit of 4");
    assert!(error.to_string().contains("more bytes"), "{error}");
}

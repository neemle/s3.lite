//! `etag::{NewReader, Wrap}`: the MD5 computing reader and the tag-carrying wrapper.
use super::common::*;
use s3lite_hash::internal::etag::{self, ETag, Tagger, VerifyError};
use tokio::io::AsyncReadExt;

fn boxed(data: &[u8]) -> etag::IoReader {
    Box::new(std::io::Cursor::new(data.to_vec()))
}

async fn drain(mut r: impl tokio::io::AsyncRead + Unpin) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    r.read_to_end(&mut out).await?;
    Ok(out)
}

#[tokio::test]
async fn computes_the_md5_of_everything_read() {
    let mut r = etag::new_reader(ctx().to_token(), boxed(DIGITS), ETag(Vec::new()), &[]);
    assert_eq!(r.e_tag().string(), EMPTY_MD5, "nothing read yet");
    let mut buffer = [0u8; 4];
    r.read_exact(&mut buffer).await.unwrap();
    let partial = r.e_tag().string();
    assert_ne!(partial, EMPTY_MD5);
    let mut rest = Vec::new();
    r.read_to_end(&mut rest).await.unwrap();
    assert_eq!(r.e_tag().string(), DIGITS_MD5, "the etag follows the content read so far");
    assert_ne!(r.e_tag().string(), partial);
}

#[tokio::test]
async fn matching_expected_etag_passes_and_wrong_one_fails_at_eof() {
    let want = etag::parse_text(DIGITS_MD5).unwrap();
    assert_eq!(drain(etag::new_reader(ctx().to_token(), boxed(DIGITS), want, &[])).await.unwrap(), DIGITS);
    let wrong = etag::parse_text(HELLO_MD5).unwrap();
    let error = drain(etag::new_reader(ctx().to_token(), boxed(DIGITS), wrong, &[])).await.expect_err("mismatch");
    let v = cause::<VerifyError>(&error).expect("typed cause");
    assert_eq!(v.expected.string(), HELLO_MD5);
    assert_eq!(v.computed.string(), DIGITS_MD5);
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
}

#[tokio::test]
async fn truncated_content_is_detected_as_a_mismatch() {
    let want = etag::parse_text(DIGITS_MD5).unwrap();
    let error = drain(etag::new_reader(ctx().to_token(), boxed(&DIGITS[..6]), want, &[])).await.expect_err("short stream");
    assert!(cause::<VerifyError>(&error).is_some());
}

#[tokio::test]
async fn forced_md5_replaces_the_computed_digest() {
    let forced = hex::decode(HELLO_MD5).unwrap();
    let mut r = etag::new_reader(ctx().to_token(), boxed(DIGITS), ETag(Vec::new()), &forced);
    assert_eq!(drain(&mut r).await.unwrap(), DIGITS);
    assert_eq!(r.e_tag().string(), HELLO_MD5);
    let expected_forced = etag::parse_text(HELLO_MD5).unwrap();
    let mut verified = etag::new_reader(ctx().to_token(), boxed(DIGITS), expected_forced, &forced);
    assert!(drain(&mut verified).await.is_ok(), "the forced value is what gets compared");
}

#[test]
fn uuid_hash_is_a_constant_digest() {
    use etag::Hash;
    let mut h = etag::new_uuid_hash(vec![1, 2, 3]);
    assert_eq!(h.write_from(b"ignored"), 7);
    assert_eq!(h.sum(vec![9]), vec![1, 2, 3], "the prefix is not echoed: the digest is the UUID");
    h.reset();
    assert_eq!((h.size(), h.block_size()), (3, 64));
}

#[tokio::test]
async fn wrap_forwards_reads_and_exposes_the_inner_tag() {
    assert!(etag::wrap(boxed(b""), None).e_tag().0.is_empty(), "no tagger, no etag");
    struct Fixed(ETag);
    impl Tagger for Fixed {
        fn e_tag(&self) -> ETag {
            self.0.clone()
        }
    }
    let tag = etag::parse_text(HELLO_MD5).unwrap();
    let w = etag::wrap(boxed(DIGITS), Some(std::sync::Arc::new(Fixed(tag.clone()))));
    assert_eq!(w.e_tag(), tag);
    assert_eq!(drain(w).await.unwrap(), DIGITS);
}

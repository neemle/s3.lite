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
    let mut r = etag::NewReader(ctx().to_token(), boxed(DIGITS), ETag(Vec::new()), &[]);
    assert_eq!(r.ETag().String(), EMPTY_MD5, "nothing read yet");
    let mut buf = [0u8; 4];
    r.read_exact(&mut buf).await.unwrap();
    let partial = r.ETag().String();
    assert_ne!(partial, EMPTY_MD5);
    let mut rest = Vec::new();
    r.read_to_end(&mut rest).await.unwrap();
    assert_eq!(r.ETag().String(), DIGITS_MD5, "the etag follows the content read so far");
    assert_ne!(r.ETag().String(), partial);
}

#[tokio::test]
async fn matching_expected_etag_passes_and_wrong_one_fails_at_eof() {
    let want = etag::Parse(DIGITS_MD5).unwrap();
    assert_eq!(drain(etag::NewReader(ctx().to_token(), boxed(DIGITS), want, &[])).await.unwrap(), DIGITS);
    let wrong = etag::Parse(HELLO_MD5).unwrap();
    let err = drain(etag::NewReader(ctx().to_token(), boxed(DIGITS), wrong, &[])).await.expect_err("mismatch");
    let v = cause::<VerifyError>(&err).expect("typed cause");
    assert_eq!(v.Expected.String(), HELLO_MD5);
    assert_eq!(v.Computed.String(), DIGITS_MD5);
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
}

#[tokio::test]
async fn truncated_content_is_detected_as_a_mismatch() {
    let want = etag::Parse(DIGITS_MD5).unwrap();
    let err = drain(etag::NewReader(ctx().to_token(), boxed(&DIGITS[..6]), want, &[])).await.expect_err("short stream");
    assert!(cause::<VerifyError>(&err).is_some());
}

#[tokio::test]
async fn forced_md5_replaces_the_computed_digest() {
    let forced = hex::decode(HELLO_MD5).unwrap();
    let mut r = etag::NewReader(ctx().to_token(), boxed(DIGITS), ETag(Vec::new()), &forced);
    assert_eq!(drain(&mut r).await.unwrap(), DIGITS);
    assert_eq!(r.ETag().String(), HELLO_MD5);
    let expected_forced = etag::Parse(HELLO_MD5).unwrap();
    let mut verified = etag::NewReader(ctx().to_token(), boxed(DIGITS), expected_forced, &forced);
    assert!(drain(&mut verified).await.is_ok(), "the forced value is what gets compared");
}

#[test]
fn uuid_hash_is_a_constant_digest() {
    use etag::Hash;
    let mut h = etag::NewUUIDHash(vec![1, 2, 3]);
    assert_eq!(h.Write(b"ignored"), 7);
    assert_eq!(h.Sum(vec![9]), vec![1, 2, 3], "the prefix is not echoed: the digest is the UUID");
    h.Reset();
    assert_eq!((h.Size(), h.BlockSize()), (3, 64));
}

#[tokio::test]
async fn wrap_forwards_reads_and_exposes_the_inner_tag() {
    assert!(etag::Wrap(boxed(b""), None).ETag().0.is_empty(), "no tagger, no etag");
    struct Fixed(ETag);
    impl Tagger for Fixed {
        fn ETag(&self) -> ETag {
            self.0.clone()
        }
    }
    let tag = etag::Parse(HELLO_MD5).unwrap();
    let w = etag::Wrap(boxed(DIGITS), Some(std::sync::Arc::new(Fixed(tag.clone()))));
    assert_eq!(w.ETag(), tag);
    assert_eq!(drain(w).await.unwrap(), DIGITS);
}

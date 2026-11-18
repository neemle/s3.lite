//! Uploads: single PUT (streaming signature, unsigned, buffered), multipart, unknown size and the low level Core API.
use s3lite_s3client::{ObjectUpload};
use crate::common::*;
use crate::fake::{Req, Resp};
use crate::memstore::{md5_hex, MemS3};
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};
use s3lite_s3client::{encrypt, PutObjectOptions, to_error_response};

fn sample(n: usize) -> Vec<u8> {
    (0..n).map(|i| ((i * 7) % 253) as u8).collect()
}

fn signature_of(request: &Req) -> String {
    request.header("authorization").unwrap().split("Signature=").nth(1).unwrap().to_string()
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(key).unwrap();
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

/// Walks the aws-chunked body of the request and checks every chunk signature against the chain AWS documents
/// (signing key of the request date, previous signature, empty headers hash, hash of the chunk); the chunks must
/// rebuild `payload` and end with the zero length chunk.
fn assert_signature_chain(request: &Req, payload: &[u8]) {
    let amz_date = request.header("x-amz-date").unwrap();
    let day = &amz_date[..8];
    let scope = format!("{day}/us-east-1/s3/aws4_request");
    let key = [day.as_bytes(), b"us-east-1", b"s3", b"aws4_request"].iter().fold(format!("AWS4{SK}").into_bytes(), |key, part| hmac_sha256(&key, part));
    let mut previous = signature_of(request);
    let mut rest = request.body.as_slice();
    let mut rebuilt = Vec::new();
    loop {
        let head_end = rest.windows(2).position(|pair| pair == b"\r\n").expect("chunk header");
        let head = std::str::from_utf8(&rest[..head_end]).unwrap();
        let (length, signature) = head.split_once(";chunk-signature=").expect("chunk signature");
        let length = usize::from_str_radix(length, 16).unwrap();
        let data = &rest[head_end + 2..head_end + 2 + length];
        assert_eq!(&rest[head_end + 2 + length..head_end + 4 + length], b"\r\n");
        let string_to_sign = format!("AWS4-HMAC-SHA256-PAYLOAD\n{amz_date}\n{scope}\n{previous}\n{}\n{}", hex::encode(Sha256::digest(b"")), hex::encode(Sha256::digest(data)));
        assert_eq!(signature, hex::encode(hmac_sha256(&key, string_to_sign.as_bytes())), "signature of a chunk of {length} bytes");
        previous = signature.to_string();
        rebuilt.extend_from_slice(data);
        rest = &rest[head_end + 4 + length..];
        if length == 0 {
            break;
        }
    }
    assert!(rest.is_empty());
    assert!(rebuilt == payload, "chunks rebuild the payload");
}

#[tokio::test]
async fn single_put_uses_the_streaming_signature_on_plain_http() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let data = sample(150_000);
    let mut options = PutObjectOptions { content_type: "text/plain".into(), cache_control: "no-cache".into(), ..Default::default() };
    options.user_metadata.insert("Color".into(), "blue".into());
    options.user_tags.insert("t".into(), "1".into());
    options.server_side_encryption = Some(encrypt::new_sse());
    let info = c.put_object(&(), ObjectUpload::new("bucket", "dir/o.bin", rd(data.clone()), data.len() as i64), options).await.unwrap();
    assert_eq!((info.bucket.as_str(), info.key.as_str(), info.size), ("bucket", "dir/o.bin", 150_000));
    assert_eq!(info.e_tag, md5_hex(&data));
    assert_eq!(s3.get("bucket/dir/o.bin").unwrap(), data);
    let r = s3.fake.last();
    assert_eq!(r.header("x-amz-content-sha256"), Some("STREAMING-AWS4-HMAC-SHA256-PAYLOAD"));
    assert_eq!(r.header("content-encoding"), Some("aws-chunked"));
    assert_eq!(r.header("x-amz-decoded-content-length"), Some("150000"));
    assert_eq!(r.header("content-length"), Some(r.body.len().to_string().as_str()));
    assert_eq!(r.header("content-type"), Some("text/plain"));
    assert_eq!(r.header("cache-control"), Some("no-cache"));
    assert_eq!(r.header("x-amz-meta-color"), Some("blue"));
    assert_eq!(r.header("x-amz-tagging"), Some("t=1"));
    assert_eq!(r.header("x-amz-server-side-encryption"), Some("AES256"));
    assert_signature_chain(&r, &data);
}

#[tokio::test]
async fn existing_content_encoding_is_kept_behind_aws_chunked() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let options = PutObjectOptions { content_encoding: "gzip".into(), ..Default::default() };
    c.put_object(&(), ObjectUpload::new("bucket", "o", rd(b"abc".to_vec()), 3), options).await.unwrap();
    assert_eq!(s3.fake.last().header("content-encoding"), Some("aws-chunked,gzip"));
    assert_eq!(s3.get("bucket/o").unwrap(), b"abc");
    // an empty object is a single terminating chunk
    c.put_object(&(), ObjectUpload::new("bucket", "empty", rd(Vec::<u8>::new()), 0), PutObjectOptions::default()).await.unwrap();
    assert_eq!(s3.get("bucket/empty").unwrap(), b"");
    assert_signature_chain(&s3.fake.last(), b"");
}

#[tokio::test]
async fn unsigned_payload_sends_the_body_as_is() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let data = sample(5000);
    let options = PutObjectOptions { disable_content_sha256: true, ..Default::default() };
    c.put_object(&(), ObjectUpload::new("bucket", "o", rd(data.clone()), data.len() as i64), options).await.unwrap();
    let r = s3.fake.last();
    assert_eq!(r.header("x-amz-content-sha256"), Some("UNSIGNED-PAYLOAD"));
    assert!(r.header("content-encoding").is_none());
    assert_eq!(r.body, data);
    assert_eq!(r.header("content-length"), Some("5000"));
    // a reader that ends early is detected after the headers went out
    let e = c.put_object(&(), ObjectUpload::new("bucket", "short", rd(vec![1u8; 10]), 100), PutObjectOptions { disable_content_sha256: true, ..Default::default() }).await.unwrap_err();
    assert_eq!(to_error_response(&e).code, "UnexpectedEOF");
}

#[tokio::test]
async fn single_put_error_paths() {
    let fake = constant(Resp::error(403, "AccessDenied", "denied")).await;
    let c = client(&fake);
    let e = c.put_object(&(), ObjectUpload::new("bucket", "o", rd(b"xyz".to_vec()), 3), PutObjectOptions::default()).await.unwrap_err();
    assert_eq!(to_error_response(&e).code, "AccessDenied");
    // the streaming path reports the final response status as well
    assert_eq!(fake.count(), 1);
    let e = c.put_object(&(), ObjectUpload::new("bucket", "o", rd(b"xyz".to_vec()), 3), PutObjectOptions { send_content_md5: true, ..Default::default() }).await.unwrap_err();
    assert_eq!(to_error_response(&e).code, "AccessDenied");
    // invalid names
    let reader = || rd(Vec::<u8>::new());
    assert_eq!(to_error_response(&c.put_object(&(), ObjectUpload::new("x", "o", reader(), 0), PutObjectOptions::default()).await.unwrap_err()).code, "InvalidBucketName");
    assert!(c.put_object(&(), ObjectUpload::new("bucket", "", reader(), 0), PutObjectOptions::default()).await.is_err());
    let e = c.put_object(&(), ObjectUpload::new("bucket", "o", reader(), -1), PutObjectOptions { disable_multipart: true, ..Default::default() }).await.unwrap_err();
    assert!(to_error_response(&e).message.contains("DisableMultipart"));
    let e = c.put_object(&(), ObjectUpload::new("bucket", "o", reader(), 6 * 1024 * 1024 * 1024 * 1024), PutObjectOptions::default()).await.unwrap_err();
    assert_eq!(to_error_response(&e).code, "EntityTooLarge");
    let e = c.put_object(&(), ObjectUpload::new("bucket", "o", reader(), 5 * 1024 * 1024 * 10001), PutObjectOptions { part_size: 5 * 1024 * 1024, ..Default::default() }).await.unwrap_err();
    assert!(to_error_response(&e).message.contains("too small"), "{}", e);
    assert_eq!(to_error_response(&e).code, "InvalidArgument");
}

struct Failing {
    after: usize,
    sent: usize,
}

impl tokio::io::AsyncRead for Failing {
    fn poll_read(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>, buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        let this = self.get_mut();
        if this.sent >= this.after {
            return std::task::Poll::Ready(Err(std::io::Error::other("disk on fire")));
        }
        let n = buffer.remaining().min(this.after - this.sent);
        buffer.put_slice(&vec![1u8; n]);
        this.sent += n;
        std::task::Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn reader_errors_abort_the_upload() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let e = c.put_object(&(), ObjectUpload::new("bucket", "o", boxed(Failing { after: 10, sent: 0 }), 1000), PutObjectOptions::default()).await.unwrap_err();
    assert_eq!(e.to_string(), "disk on fire");
    let e = c.put_object(&(), ObjectUpload::new("bucket", "o", boxed(Failing { after: 10, sent: 0 }), 1000), PutObjectOptions { send_content_md5: true, ..Default::default() }).await.unwrap_err();
    assert_eq!(e.to_string(), "disk on fire");
    // unknown size: the multipart upload that was started is aborted
    let e = c.put_object(&(), ObjectUpload::new("bucket", "o", boxed(Failing { after: 10, sent: 0 }), -1), PutObjectOptions::default()).await.unwrap_err();
    assert_eq!(e.to_string(), "disk on fire");
    assert_eq!(s3.state.lock().unwrap().aborted.len(), 1);
    assert!(s3.get("bucket/o").is_none());
}

#[tokio::test]
async fn known_size_multipart_upload_splits_into_parts() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let data = sample(11 * 1024 * 1024);
    let options = PutObjectOptions { part_size: 5 * 1024 * 1024, content_type: "application/x-test".into(), ..Default::default() };
    let info = c.put_object(&(), ObjectUpload::new("bucket", "big", rd(data.clone()), data.len() as i64), options).await.unwrap();
    assert_eq!(info.size, data.len() as i64);
    assert!(info.e_tag.ends_with("-3"), "{}", info.e_tag);
    assert_eq!(info.version_id, "v-complete");
    assert!(info.location.starts_with("http://x/"));
    assert!(s3.get("bucket/big").unwrap() == data);
    let reqs = s3.fake.requests();
    let parts: Vec<&Req> = reqs.iter().filter(|r| r.has_query("partNumber")).collect();
    assert_eq!(parts.len(), 3);
    assert_eq!(parts[0].header("x-amz-decoded-content-length"), Some("5242880"));
    assert_eq!(parts[2].header("x-amz-decoded-content-length"), Some("1048576"));
    let init = reqs.iter().find(|r| r.has_query("uploads")).unwrap();
    assert_eq!(init.header("content-type"), Some("application/x-test"));
    let complete = reqs.last().unwrap();
    assert!(complete.header("content-type").is_none() || complete.header("content-type") != Some("application/x-test"));
    assert!(complete.body_str().contains("<PartNumber>3</PartNumber>"));
}

#[tokio::test]
async fn failing_part_aborts_the_multipart_upload() {
    let s3 = MemS3::start().await;
    s3.state.lock().unwrap().fail_part = Some(2);
    let c = client(&s3.fake);
    let data = sample(11 * 1024 * 1024);
    let options = PutObjectOptions { part_size: 5 * 1024 * 1024, ..Default::default() };
    let e = c.put_object(&(), ObjectUpload::new("bucket", "big", rd(data.clone()), data.len() as i64), options).await.unwrap_err();
    assert_eq!(to_error_response(&e).code, "InvalidPart");
    assert_eq!(s3.state.lock().unwrap().aborted, vec!["upload-1".to_string()]);
    assert!(s3.get("bucket/big").is_none());
    // a failing initiate is reported as is
    let broken = constant(Resp::error(403, "AccessDenied", "denied")).await;
    let e = client(&broken).put_object(&(), ObjectUpload::new("bucket", "big", rd(vec![0u8; 16]), 11 * 1024 * 1024), PutObjectOptions { part_size: 5 * 1024 * 1024, ..Default::default() }).await.unwrap_err();
    assert_eq!(to_error_response(&e).code, "AccessDenied");
}

#[tokio::test]
async fn replicated_multipart_validates_the_source_version_id() {
    let s3 = MemS3::start().await;
    let c = core(&s3.fake);
    let bad = PutObjectOptions { internal: s3lite_s3client::AdvancedPutOptions { source_version_id: "not-a-uuid".into(), ..Default::default() }, ..Default::default() };
    let e = c.new_multipart_upload(&(), "bucket", "o", bad.clone()).await.unwrap_err();
    assert!(to_error_response(&e).message.contains("invalid versionId"), "{}", e);
    let e = client(&s3.fake).put_object(&(), ObjectUpload::new("bucket", "o", rd(Vec::<u8>::new()), -1), bad).await.unwrap_err();
    assert_eq!(to_error_response(&e).code, "InvalidArgument");
    for v in ["null", "6f1d8f44-2a1f-4a6e-9c8c-0d6a3c1c8a11"] {
        let ok = PutObjectOptions { internal: s3lite_s3client::AdvancedPutOptions { source_version_id: v.into(), ..Default::default() }, ..Default::default() };
        c.new_multipart_upload(&(), "bucket", "o", ok).await.unwrap();
        assert_eq!(s3.fake.last().q("versionId"), Some(v));
    }
}

#[tokio::test]
async fn initiate_without_upload_id_is_an_error() {
    let fake = constant(Resp::xml(200, "<InitiateMultipartUploadResult/>")).await;
    let e = core(&fake).new_multipart_upload(&(), "bucket", "o", PutObjectOptions::default()).await.unwrap_err();
    assert_eq!(to_error_response(&e).code, "InternalError");
}


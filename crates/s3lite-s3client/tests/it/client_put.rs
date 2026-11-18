//! Uploads: single PUT (streaming signature, unsigned, buffered), multipart, unknown size and the low level Core API.
use s3lite_s3client::{ObjectUpload, PayloadChecksums, PartUpload};
use s3lite_time::Timestamp;
use crate::common::*;
use crate::fake::{Fake, Req, Resp};
use crate::memstore::{md5_hex, MemS3};
use base64::Engine as _;
use s3lite_s3client::{UploadRef};
use s3lite_s3client::signer::{StreamingChunker, streaming_size};
use s3lite_s3client::{encrypt, CHECKSUM_CRC32, CHECKSUM_CRC32_C, CHECKSUM_CRC64_NVME, CHECKSUM_FULL_OBJECT_CRC32, CHECKSUM_SHA1, CHECKSUM_SHA256, CompletePart, PutObjectOptions, PutObjectPartOptions, to_error_response};

fn sample(n: usize) -> Vec<u8> {
    (0..n).map(|i| ((i * 7) % 253) as u8).collect()
}

fn b64(raw: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(raw)
}

fn signature_of(request: &Req) -> String {
    request.header("authorization").unwrap().split("Signature=").nth(1).unwrap().to_string()
}

fn time_of(request: &Req) -> Timestamp {
    let d = chrono::NaiveDateTime::parse_from_str(request.header("x-amz-date").unwrap(), "%Y%m%dT%H%M%SZ").unwrap();
    Timestamp(chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(d, chrono::Utc))
}

/// Rebuilds the aws-chunked framing with the signature chain of the request and compares byte by byte.
fn assert_signature_chain(request: &Req, payload: &[u8]) {
    let mut ch = StreamingChunker::new(SK, "us-east-1", time_of(request), &signature_of(request));
    let mut expect = Vec::new();
    for part in payload.chunks(64 * 1024) {
        expect.extend(ch.chunk(part));
    }
    expect.extend(ch.chunk(&[]));
    assert_eq!(request.body.len(), expect.len());
    assert!(request.body == expect, "chunk signature chain differs");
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
    assert_eq!(r.header("content-length"), Some(streaming_size(150_000, 65536).to_string().as_str()));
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
async fn md5_and_checksum_options_buffer_the_body_and_add_headers() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let data = sample(2000);
    let put = |options: PutObjectOptions| {
        let c = c.clone();
        let d = data.clone();
        async move { c.put_object(&(), ObjectUpload::new("bucket", "o", rd(d.clone()), d.len() as i64), options).await.unwrap() }
    };
    put(PutObjectOptions { send_content_md5: true, ..Default::default() }).await;
    let r = s3.fake.last();
    assert_eq!(r.header("content-md5"), Some(s3lite_s3client::s3utils::sum_md5_base64(&data).as_str()));
    assert_eq!(r.header("x-amz-content-sha256"), Some(s3lite_s3client::s3utils::sum_sha256_hex(&data).as_str()));
    assert_eq!(r.body, data, "buffered requests are not chunk signed");
    put(PutObjectOptions { checksum: CHECKSUM_CRC32, ..Default::default() }).await;
    assert_eq!(s3.fake.last().header("x-amz-checksum-crc32"), Some(b64(&crc32fast::hash(&data).to_be_bytes()).as_str()));
    put(PutObjectOptions { checksum: CHECKSUM_CRC32_C, ..Default::default() }).await;
    assert_eq!(s3.fake.last().header("x-amz-checksum-crc32c"), Some(b64(&crc32c::crc32c(&data).to_be_bytes()).as_str()));
    put(PutObjectOptions { checksum: CHECKSUM_SHA1, ..Default::default() }).await;
    {
        use sha1::Digest;
        assert_eq!(s3.fake.last().header("x-amz-checksum-sha1"), Some(b64(&sha1::Sha1::digest(&data)).as_str()));
    }
    put(PutObjectOptions { checksum: CHECKSUM_SHA256, ..Default::default() }).await;
    assert_eq!(s3.fake.last().header("x-amz-checksum-sha256"), Some(b64(&hex::decode(s3lite_s3client::s3utils::sum_sha256_hex(&data)).unwrap()).as_str()));
    put(PutObjectOptions { checksum: CHECKSUM_CRC64_NVME, ..Default::default() }).await;
    let mut d = crc64fast_nvme::Digest::new();
    d.write(&data);
    assert_eq!(s3.fake.last().header("x-amz-checksum-crc64nvme"), Some(b64(&d.sum64().to_be_bytes()).as_str()));
    // a short reader with a buffered upload
    let e = c.put_object(&(), ObjectUpload::new("bucket", "short", rd(vec![0u8; 5]), 50), PutObjectOptions { send_content_md5: true, ..Default::default() }).await.unwrap_err();
    assert_eq!(to_error_response(&e).code, "UnexpectedEOF");
    assert!(to_error_response(&e).message.contains("Data read 5 is not equal to the size 50"));
}

#[tokio::test]
async fn upload_info_reflects_response_headers() {
    let fake = constant(
        Resp::ok()
            .header("ETag", "\"e1\"")
            .header("x-amz-version-id", "ver")
            .header("Last-Modified", "Tue, 02 Jan 2024 03:04:05 GMT")
            .header("x-amz-expiration", "expiry-date=\"Fri, 21 Dec 2012 00:00:00 GMT\", rule-id=\"r\"")
            .header("x-amz-checksum-crc32", "1")
            .header("x-amz-checksum-crc32c", "2")
            .header("x-amz-checksum-sha1", "3")
            .header("x-amz-checksum-sha256", "4")
            .header("x-amz-checksum-crc64nvme", "5")
            .header("x-amz-checksum-type", "FULL_OBJECT"),
    )
    .await;
    let c = client(&fake);
    let i = c.put_object(&(), ObjectUpload::new("bucket", "o", rd(b"x".to_vec()), 1), PutObjectOptions { internal: s3lite_s3client::AdvancedPutOptions { source_version_id: "sv".into(), ..Default::default() }, ..Default::default() }).await.unwrap();
    assert_eq!((i.e_tag.as_str(), i.version_id.as_str(), i.expiration_rule_id.as_str()), ("e1", "ver", "r"));
    assert_eq!(i.last_modified.timestamp(), 1704164645);
    assert_eq!(i.expiration.timestamp(), 1356048000);
    assert_eq!((i.checksum_crc32.as_str(), i.checksum_crc32_c.as_str(), i.checksum_sha1.as_str(), i.checksum_sha256.as_str(), i.checksum_crc64_nvme.as_str(), i.checksum_mode.as_str()), ("1", "2", "3", "4", "5", "FULL_OBJECT"));
    assert_eq!(fake.last().q("versionId"), Some("sv"));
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
async fn multipart_with_checksums_buffers_each_part() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let data = sample(6 * 1024 * 1024);
    let options = PutObjectOptions { part_size: 5 * 1024 * 1024, checksum: CHECKSUM_FULL_OBJECT_CRC32, ..Default::default() };
    c.put_object(&(), ObjectUpload::new("bucket", "big", rd(data.clone()), data.len() as i64), options).await.unwrap();
    assert!(s3.get("bucket/big").unwrap() == data);
    let reqs = s3.fake.requests();
    let init = reqs.iter().find(|r| r.has_query("uploads")).unwrap();
    assert_eq!((init.header("x-amz-checksum-algorithm"), init.header("x-amz-checksum-type")), (Some("CRC32"), Some("FULL_OBJECT")));
    let first = reqs.iter().find(|r| r.q("partNumber") == Some("1")).unwrap();
    assert!(first.header("x-amz-checksum-crc32").is_some());
    assert!(first.header("content-encoding").is_none());
    // MD5 per part
    let options = PutObjectOptions { part_size: 5 * 1024 * 1024, send_content_md5: true, ..Default::default() };
    c.put_object(&(), ObjectUpload::new("bucket", "big2", rd(data.clone()), data.len() as i64), options).await.unwrap();
    let last_part = s3.fake.requests().into_iter().rev().find(|r| r.has_query("partNumber")).unwrap();
    assert!(last_part.header("content-md5").is_some());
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
async fn unknown_size_upload_is_always_multipart() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let data = sample(11 * 1024 * 1024);
    let info = c.put_object(&(), ObjectUpload::new("bucket", "stream", rd(data.clone()), -1), PutObjectOptions { part_size: 5 * 1024 * 1024, ..Default::default() }).await.unwrap();
    assert_eq!(info.size, data.len() as i64);
    assert!(s3.get("bucket/stream").unwrap() == data);
    // empty stream: one empty part
    let info = c.put_object(&(), ObjectUpload::new("bucket", "empty", rd(Vec::<u8>::new()), -1), PutObjectOptions::default()).await.unwrap();
    assert_eq!(info.size, 0);
    assert_eq!(s3.get("bucket/empty").unwrap(), b"");
    // exactly one part worth of data
    let one = sample(5 * 1024 * 1024);
    c.put_object(&(), ObjectUpload::new("bucket", "one", rd(one.clone()), -1), PutObjectOptions { part_size: 5 * 1024 * 1024, ..Default::default() }).await.unwrap();
    assert!(s3.get("bucket/one").unwrap() == one);
    // checksum + sse travel with every part
    let small = sample(1000);
    let options = PutObjectOptions { checksum: CHECKSUM_SHA256, send_content_md5: true, server_side_encryption: Some(encrypt::new_sse()), ..Default::default() };
    c.put_object(&(), ObjectUpload::new("bucket", "chk", rd(small.clone()), -1), options).await.unwrap();
    let part = s3.fake.requests().into_iter().find(|r| r.q("partNumber") == Some("1") && r.header("x-amz-checksum-sha256").is_some()).unwrap();
    assert_eq!(part.header("x-amz-server-side-encryption"), Some("AES256"));
    assert!(part.header("content-md5").is_some());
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

#[tokio::test]
async fn core_multipart_primitives() {
    let s3 = MemS3::start().await;
    let core = s3lite_s3client::new_core(&s3.fake.host(), s3lite_s3client::Options::<()> { creds: s3lite_s3client::credentials::new_static_v4(AK, SK, ""), region: "us-east-1".into(), ..Default::default() }).unwrap();
    let id = core.new_multipart_upload(&(), "bucket", "o", PutObjectOptions::default()).await.unwrap();
    let p1 = core.put_object_part(&(), PartUpload::new(UploadRef::new("bucket", "o", &id), 1, rd(b"hello ".to_vec()), 6), PutObjectPartOptions::default()).await.unwrap();
    assert_eq!((p1.part_number, p1.size), (1, 6));
    assert_eq!(p1.e_tag, md5_hex(b"hello "));
    // unknown size is buffered
    let p2 = core
        .put_object_part(&(), PartUpload::new(UploadRef::new("bucket", "o", &id), 2, rd(b"world".to_vec()), -1), PutObjectPartOptions { md5_base64: s3lite_s3client::s3utils::sum_md5_base64(b"world"), ..Default::default() })
        .await
        .unwrap();
    assert_eq!(p2.size, 5);
    assert!(s3.fake.last().header("content-md5").is_some());
    // part options: sse, custom headers, unsigned
    let mut custom = s3lite_s3client::Header::default();
    custom.set("x-amz-meta-part", "yes");
    let p3 = core
        .put_object_part(&(), PartUpload::new(UploadRef::new("bucket", "o", &id), 3, rd(b"!".to_vec()), 1), PutObjectPartOptions { sse: Some(encrypt::new_sse()), custom_header: custom, disable_content_sha256: true, ..Default::default() })
        .await
        .unwrap();
    let last = s3.fake.last();
    assert_eq!((last.header("x-amz-meta-part"), last.header("x-amz-server-side-encryption"), last.header("x-amz-content-sha256")), (Some("yes"), Some("AES256"), Some("UNSIGNED-PAYLOAD")));
    let listed = core.list_object_parts(&(), UploadRef::new("bucket", "o", &id), 0, 0).await.unwrap();
    assert_eq!(listed.iter().map(|p| (p.part_number, p.size)).collect::<Vec<_>>(), vec![(1, 6), (2, 5), (3, 1)]);
    assert_eq!(listed[0].e_tag, md5_hex(b"hello "));
    assert_eq!(listed[0].last_modified.timestamp(), 1704164645);
    let done = core
        .complete_multipart_upload(&(), UploadRef::new("bucket", "o", &id), vec![
                CompletePart { part_number: 2, e_tag: p2.e_tag.clone(), checksum_sha256: "cs".into(), ..Default::default() },
                CompletePart { part_number: 3, e_tag: p3.e_tag.clone(), ..Default::default() },
                CompletePart { part_number: 1, e_tag: p1.e_tag.clone(), checksum_crc32: "a".into(), checksum_crc32_c: "b".into(), checksum_sha1: "c".into(), checksum_crc64_nvme: "d".into(), ..Default::default() },
            ], PutObjectOptions { user_metadata: [("k".to_string(), "v".to_string())].into(), ..Default::default() })
        .await
        .unwrap();
    assert_eq!(s3.get("bucket/o").unwrap(), b"hello world!");
    assert!(done.e_tag.ends_with("-3"));
    let body = s3.fake.last().body_str();
    assert!(body.find("<PartNumber>1</PartNumber>").unwrap() < body.find("<PartNumber>2</PartNumber>").unwrap(), "parts are sorted: {body}");
    for part in ["<ChecksumSHA256>cs</ChecksumSHA256>", "<ChecksumCRC32>a</ChecksumCRC32>", "<ChecksumCRC32C>b</ChecksumCRC32C>", "<ChecksumSHA1>c</ChecksumSHA1>", "<ChecksumCRC64NVME>d</ChecksumCRC64NVME>"] {
        assert!(body.contains(part), "{}", part);
    }
    assert_eq!(s3.fake.last().header("x-amz-meta-k"), Some("v"));
    // abort
    let id2 = core.new_multipart_upload(&(), "bucket", "o2", PutObjectOptions::default()).await.unwrap();
    core.abort_multipart_upload(&(), "bucket", "o2", &id2).await.unwrap();
    assert_eq!(s3.state.lock().unwrap().aborted, vec![id2]);
    // argument errors
    let r = || rd(Vec::<u8>::new());
    assert!(core.put_object_part(&(), PartUpload::new(UploadRef::new("bucket", "o", &id), 0, r(), 0), Default::default()).await.unwrap_err().to_string().contains("Part number"));
    assert!(core.put_object_part(&(), PartUpload::new(UploadRef::new("bucket", "o", ""), 1, r(), 0), Default::default()).await.unwrap_err().to_string().contains("UploadID"));
    assert!(core.put_object_part(&(), PartUpload::new(UploadRef::new("x", "o", &id), 1, r(), 0), Default::default()).await.is_err());
    assert!(core.put_object_part(&(), PartUpload::new(UploadRef::new("bucket", "", &id), 1, r(), 0), Default::default()).await.is_err());
    assert!(core.list_object_parts(&(), UploadRef::new("bucket", "o", ""), 0, 0).await.unwrap_err().to_string().contains("UploadID"));
    assert!(core.list_object_parts(&(), UploadRef::new("x", "o", "u"), 0, 0).await.is_err());
    assert!(core.list_object_parts(&(), UploadRef::new("bucket", "", "u"), 0, 0).await.is_err());
    assert!(core.abort_multipart_upload(&(), "bucket", "o", "").await.unwrap_err().to_string().contains("UploadID"));
    assert!(core.abort_multipart_upload(&(), "x", "o", "u").await.is_err());
    assert!(core.abort_multipart_upload(&(), "bucket", "", "u").await.is_err());
    assert!(core.complete_multipart_upload(&(), UploadRef::new("x", "o", "u"), vec![], Default::default()).await.is_err());
    assert!(core.complete_multipart_upload(&(), UploadRef::new("bucket", "", "u"), vec![], Default::default()).await.is_err());
    assert!(core.new_multipart_upload(&(), "x", "o", Default::default()).await.is_err());
    assert!(core.new_multipart_upload(&(), "bucket", "", Default::default()).await.is_err());
    assert_eq!(to_error_response(&core.complete_multipart_upload(&(), UploadRef::new("bucket", "o", "nope"), vec![], Default::default()).await.unwrap_err()).code, "NoSuchUpload");
}

#[tokio::test]
async fn list_parts_follows_pagination_unless_limited() {
    let fake = Fake::start(|r| match r.q("part-number-marker") {
        None => Resp::xml(200, "<ListPartsResult><IsTruncated>true</IsTruncated><NextPartNumberMarker>1</NextPartNumberMarker><Part><PartNumber>1</PartNumber><ETag>&quot;a&quot;</ETag><Size>1</Size><ChecksumCRC32>x</ChecksumCRC32><ChecksumCRC32C>x</ChecksumCRC32C><ChecksumSHA1>x</ChecksumSHA1><ChecksumSHA256>x</ChecksumSHA256><ChecksumCRC64NVME>x</ChecksumCRC64NVME></Part></ListPartsResult>"),
        Some("1") => Resp::xml(200, "<ListPartsResult><IsTruncated>true</IsTruncated><NextPartNumberMarker>0</NextPartNumberMarker><Part><PartNumber>2</PartNumber><ETag>&quot;b&quot;</ETag><Size>2</Size></Part></ListPartsResult>"),
        _ => Resp::xml(200, "<ListPartsResult/>"),
    })
    .await;
    let core = s3lite_s3client::new_core(&fake.host(), s3lite_s3client::Options::<()> { creds: s3lite_s3client::credentials::new_static_v4(AK, SK, ""), region: "us-east-1".into(), ..Default::default() }).unwrap();
    let all = core.list_object_parts(&(), UploadRef::new("bucket", "o", "u"), 0, 0).await.unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].checksum_crc64_nvme, "x");
    assert_eq!(fake.count(), 2);
    // with maxParts the caller pages itself
    let limited = core.list_object_parts(&(), UploadRef::new("bucket", "o", "u"), 0, 1).await.unwrap();
    assert_eq!(limited.len(), 1);
    assert_eq!(fake.last().q("max-parts"), Some("1"));
    let from = core.list_object_parts(&(), UploadRef::new("bucket", "o", "u"), 1, 1).await.unwrap();
    assert_eq!(from[0].part_number, 2);
}

#[tokio::test]
async fn core_put_object_takes_digests_from_the_caller() {
    let s3 = MemS3::start().await;
    let core = s3lite_s3client::new_core(&s3.fake.host(), s3lite_s3client::Options::<()> { creds: s3lite_s3client::credentials::new_static_v4(AK, SK, ""), region: "us-east-1".into(), ..Default::default() }).unwrap();
    let data = b"core put".to_vec();
    let md5 = s3lite_s3client::s3utils::sum_md5_base64(&data);
    let sha = s3lite_s3client::s3utils::sum_sha256_hex(&data);
    core.put_object(&(), ObjectUpload::new("bucket", "o", rd(data.clone()), data.len() as i64), PayloadChecksums::new(&md5, &sha), PutObjectOptions::default()).await.unwrap();
    let r = s3.fake.last();
    assert_eq!((r.header("content-md5"), r.header("x-amz-content-sha256")), (Some(md5.as_str()), Some(sha.as_str())));
    assert_eq!(s3.get("bucket/o").unwrap(), data);
    assert!(core.put_object(&(), ObjectUpload::new("x", "o", rd(vec![]), 0), PayloadChecksums::new("", ""), PutObjectOptions::default()).await.is_err());
    assert!(core.put_object(&(), ObjectUpload::new("bucket", "", rd(vec![]), 0), PayloadChecksums::new("", ""), PutObjectOptions::default()).await.is_err());
}

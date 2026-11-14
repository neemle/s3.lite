//! Uploads: single PUT (streaming signature, unsigned, buffered), multipart, unknown size and the low level Core API.
use crate::common::*;
use crate::fake::{Fake, Req, Resp};
use crate::memstore::{md5_hex, MemS3};
use base64::Engine as _;
use s3lite_gostd::domain::kernel::gotime;
use s3lite_s3client::signer::{StreamingChunker, StreamingSize};
use s3lite_s3client::{encrypt, ChecksumCRC32, ChecksumCRC32C, ChecksumCRC64NVME, ChecksumFullObjectCRC32, ChecksumSHA1, ChecksumSHA256, CompletePart, PutObjectOptions, PutObjectPartOptions, ToErrorResponse};
use std::io::Cursor;

fn sample(n: usize) -> Vec<u8> {
    (0..n).map(|i| ((i * 7) % 253) as u8).collect()
}

fn b64(raw: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(raw)
}

fn signature_of(req: &Req) -> String {
    req.header("authorization").unwrap().split("Signature=").nth(1).unwrap().to_string()
}

fn time_of(req: &Req) -> gotime::Time {
    let d = chrono::NaiveDateTime::parse_from_str(req.header("x-amz-date").unwrap(), "%Y%m%dT%H%M%SZ").unwrap();
    gotime::Time(chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(d, chrono::Utc))
}

/// Rebuilds the aws-chunked framing with the signature chain of the request and compares byte by byte.
fn assert_signature_chain(req: &Req, payload: &[u8]) {
    let mut ch = StreamingChunker::new(SK, "us-east-1", time_of(req), &signature_of(req));
    let mut expect = Vec::new();
    for part in payload.chunks(64 * 1024) {
        expect.extend(ch.chunk(part));
    }
    expect.extend(ch.chunk(&[]));
    assert_eq!(req.body.len(), expect.len());
    assert!(req.body == expect, "chunk signature chain differs");
}

#[tokio::test]
async fn single_put_uses_the_streaming_signature_on_plain_http() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let data = sample(150_000);
    let mut opts = PutObjectOptions { ContentType: "text/plain".into(), CacheControl: "no-cache".into(), ..Default::default() };
    opts.UserMetadata.insert("Color".into(), "blue".into());
    opts.UserTags.insert("t".into(), "1".into());
    opts.ServerSideEncryption = Some(encrypt::NewSSE());
    let info = c.PutObject(&(), "bucket", "dir/o.bin", Cursor::new(data.clone()), data.len() as i64, opts).await.unwrap();
    assert_eq!((info.Bucket.as_str(), info.Key.as_str(), info.Size), ("bucket", "dir/o.bin", 150_000));
    assert_eq!(info.ETag, md5_hex(&data));
    assert_eq!(s3.get("bucket/dir/o.bin").unwrap(), data);
    let r = s3.fake.last();
    assert_eq!(r.header("x-amz-content-sha256"), Some("STREAMING-AWS4-HMAC-SHA256-PAYLOAD"));
    assert_eq!(r.header("content-encoding"), Some("aws-chunked"));
    assert_eq!(r.header("x-amz-decoded-content-length"), Some("150000"));
    assert_eq!(r.header("content-length"), Some(StreamingSize(150_000, 65536).to_string().as_str()));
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
    let opts = PutObjectOptions { ContentEncoding: "gzip".into(), ..Default::default() };
    c.PutObject(&(), "bucket", "o", Cursor::new(b"abc".to_vec()), 3, opts).await.unwrap();
    assert_eq!(s3.fake.last().header("content-encoding"), Some("aws-chunked,gzip"));
    assert_eq!(s3.get("bucket/o").unwrap(), b"abc");
    // an empty object is a single terminating chunk
    c.PutObject(&(), "bucket", "empty", Cursor::new(Vec::<u8>::new()), 0, PutObjectOptions::default()).await.unwrap();
    assert_eq!(s3.get("bucket/empty").unwrap(), b"");
    assert_signature_chain(&s3.fake.last(), b"");
}

#[tokio::test]
async fn unsigned_payload_sends_the_body_as_is() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let data = sample(5000);
    let opts = PutObjectOptions { DisableContentSha256: true, ..Default::default() };
    c.PutObject(&(), "bucket", "o", Cursor::new(data.clone()), data.len() as i64, opts).await.unwrap();
    let r = s3.fake.last();
    assert_eq!(r.header("x-amz-content-sha256"), Some("UNSIGNED-PAYLOAD"));
    assert!(r.header("content-encoding").is_none());
    assert_eq!(r.body, data);
    assert_eq!(r.header("content-length"), Some("5000"));
    // a reader that ends early is detected after the headers went out
    let e = c.PutObject(&(), "bucket", "short", Cursor::new(vec![1u8; 10]), 100, PutObjectOptions { DisableContentSha256: true, ..Default::default() }).await.unwrap_err();
    assert_eq!(ToErrorResponse(&e).Code, "UnexpectedEOF");
}

#[tokio::test]
async fn md5_and_checksum_options_buffer_the_body_and_add_headers() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let data = sample(2000);
    let put = |opts: PutObjectOptions| {
        let c = c.clone();
        let d = data.clone();
        async move { c.PutObject(&(), "bucket", "o", Cursor::new(d.clone()), d.len() as i64, opts).await.unwrap() }
    };
    put(PutObjectOptions { SendContentMd5: true, ..Default::default() }).await;
    let r = s3.fake.last();
    assert_eq!(r.header("content-md5"), Some(s3lite_s3client::s3utils::SumMD5Base64(&data).as_str()));
    assert_eq!(r.header("x-amz-content-sha256"), Some(s3lite_s3client::s3utils::SumSHA256Hex(&data).as_str()));
    assert_eq!(r.body, data, "buffered requests are not chunk signed");
    put(PutObjectOptions { Checksum: ChecksumCRC32, ..Default::default() }).await;
    assert_eq!(s3.fake.last().header("x-amz-checksum-crc32"), Some(b64(&crc32fast::hash(&data).to_be_bytes()).as_str()));
    put(PutObjectOptions { Checksum: ChecksumCRC32C, ..Default::default() }).await;
    assert_eq!(s3.fake.last().header("x-amz-checksum-crc32c"), Some(b64(&crc32c::crc32c(&data).to_be_bytes()).as_str()));
    put(PutObjectOptions { Checksum: ChecksumSHA1, ..Default::default() }).await;
    {
        use sha1::Digest;
        assert_eq!(s3.fake.last().header("x-amz-checksum-sha1"), Some(b64(&sha1::Sha1::digest(&data)).as_str()));
    }
    put(PutObjectOptions { Checksum: ChecksumSHA256, ..Default::default() }).await;
    assert_eq!(s3.fake.last().header("x-amz-checksum-sha256"), Some(b64(&hex::decode(s3lite_s3client::s3utils::SumSHA256Hex(&data)).unwrap()).as_str()));
    put(PutObjectOptions { Checksum: ChecksumCRC64NVME, ..Default::default() }).await;
    let mut d = crc64fast_nvme::Digest::new();
    d.write(&data);
    assert_eq!(s3.fake.last().header("x-amz-checksum-crc64nvme"), Some(b64(&d.sum64().to_be_bytes()).as_str()));
    // a short reader with a buffered upload
    let e = c.PutObject(&(), "bucket", "short", Cursor::new(vec![0u8; 5]), 50, PutObjectOptions { SendContentMd5: true, ..Default::default() }).await.unwrap_err();
    assert_eq!(ToErrorResponse(&e).Code, "UnexpectedEOF");
    assert!(ToErrorResponse(&e).Message.contains("Data read 5 is not equal to the size 50"));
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
    let i = c.PutObject(&(), "bucket", "o", Cursor::new(b"x".to_vec()), 1, PutObjectOptions { Internal: s3lite_s3client::AdvancedPutOptions { SourceVersionID: "sv".into(), ..Default::default() }, ..Default::default() }).await.unwrap();
    assert_eq!((i.ETag.as_str(), i.VersionID.as_str(), i.ExpirationRuleID.as_str()), ("e1", "ver", "r"));
    assert_eq!(i.LastModified.timestamp(), 1704164645);
    assert_eq!(i.Expiration.timestamp(), 1356048000);
    assert_eq!((i.ChecksumCRC32.as_str(), i.ChecksumCRC32C.as_str(), i.ChecksumSHA1.as_str(), i.ChecksumSHA256.as_str(), i.ChecksumCRC64NVME.as_str(), i.ChecksumMode.as_str()), ("1", "2", "3", "4", "5", "FULL_OBJECT"));
    assert_eq!(fake.last().q("versionId"), Some("sv"));
}

#[tokio::test]
async fn single_put_error_paths() {
    let fake = constant(Resp::error(403, "AccessDenied", "denied")).await;
    let c = client(&fake);
    let e = c.PutObject(&(), "bucket", "o", Cursor::new(b"xyz".to_vec()), 3, PutObjectOptions::default()).await.unwrap_err();
    assert_eq!(ToErrorResponse(&e).Code, "AccessDenied");
    // the streaming path reports the final response status as well
    assert_eq!(fake.count(), 1);
    let e = c.PutObject(&(), "bucket", "o", Cursor::new(b"xyz".to_vec()), 3, PutObjectOptions { SendContentMd5: true, ..Default::default() }).await.unwrap_err();
    assert_eq!(ToErrorResponse(&e).Code, "AccessDenied");
    // invalid names
    let reader = || Cursor::new(Vec::<u8>::new());
    assert_eq!(ToErrorResponse(&c.PutObject(&(), "x", "o", reader(), 0, PutObjectOptions::default()).await.unwrap_err()).Code, "InvalidBucketName");
    assert!(c.PutObject(&(), "bucket", "", reader(), 0, PutObjectOptions::default()).await.is_err());
    let e = c.PutObject(&(), "bucket", "o", reader(), -1, PutObjectOptions { DisableMultipart: true, ..Default::default() }).await.unwrap_err();
    assert!(ToErrorResponse(&e).Message.contains("DisableMultipart"));
    let e = c.PutObject(&(), "bucket", "o", reader(), 6 * 1024 * 1024 * 1024 * 1024, PutObjectOptions::default()).await.unwrap_err();
    assert_eq!(ToErrorResponse(&e).Code, "EntityTooLarge");
    let e = c.PutObject(&(), "bucket", "o", reader(), 5 * 1024 * 1024 * 10001, PutObjectOptions { PartSize: 5 * 1024 * 1024, ..Default::default() }).await.unwrap_err();
    assert!(ToErrorResponse(&e).Message.contains("too small"), "{}", e);
    assert_eq!(ToErrorResponse(&e).Code, "InvalidArgument");
}

struct Failing {
    after: usize,
    sent: usize,
}

#[async_trait::async_trait]
impl s3lite_gostd::vendor::io::Reader for Failing {
    async fn Read(&mut self, p: &mut [u8]) -> anyhow::Result<usize> {
        if self.sent >= self.after {
            return Err(anyhow::anyhow!("disk on fire"));
        }
        let n = p.len().min(self.after - self.sent);
        for b in p[..n].iter_mut() {
            *b = 1;
        }
        self.sent += n;
        Ok(n)
    }
}

#[tokio::test]
async fn reader_errors_abort_the_upload() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let e = c.PutObject(&(), "bucket", "o", Failing { after: 10, sent: 0 }, 1000, PutObjectOptions::default()).await.unwrap_err();
    assert_eq!(e.to_string(), "disk on fire");
    let e = c.PutObject(&(), "bucket", "o", Failing { after: 10, sent: 0 }, 1000, PutObjectOptions { SendContentMd5: true, ..Default::default() }).await.unwrap_err();
    assert_eq!(e.to_string(), "disk on fire");
    // unknown size: the multipart upload that was started is aborted
    let e = c.PutObject(&(), "bucket", "o", Failing { after: 10, sent: 0 }, -1, PutObjectOptions::default()).await.unwrap_err();
    assert_eq!(e.to_string(), "disk on fire");
    assert_eq!(s3.state.lock().unwrap().aborted.len(), 1);
    assert!(s3.get("bucket/o").is_none());
}

#[tokio::test]
async fn known_size_multipart_upload_splits_into_parts() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let data = sample(11 * 1024 * 1024);
    let opts = PutObjectOptions { PartSize: 5 * 1024 * 1024, ContentType: "application/x-test".into(), ..Default::default() };
    let info = c.PutObject(&(), "bucket", "big", Cursor::new(data.clone()), data.len() as i64, opts).await.unwrap();
    assert_eq!(info.Size, data.len() as i64);
    assert!(info.ETag.ends_with("-3"), "{}", info.ETag);
    assert_eq!(info.VersionID, "v-complete");
    assert!(info.Location.starts_with("http://x/"));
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
    let opts = PutObjectOptions { PartSize: 5 * 1024 * 1024, Checksum: ChecksumFullObjectCRC32, ..Default::default() };
    c.PutObject(&(), "bucket", "big", Cursor::new(data.clone()), data.len() as i64, opts).await.unwrap();
    assert!(s3.get("bucket/big").unwrap() == data);
    let reqs = s3.fake.requests();
    let init = reqs.iter().find(|r| r.has_query("uploads")).unwrap();
    assert_eq!((init.header("x-amz-checksum-algorithm"), init.header("x-amz-checksum-type")), (Some("CRC32"), Some("FULL_OBJECT")));
    let first = reqs.iter().find(|r| r.q("partNumber") == Some("1")).unwrap();
    assert!(first.header("x-amz-checksum-crc32").is_some());
    assert!(first.header("content-encoding").is_none());
    // MD5 per part
    let opts = PutObjectOptions { PartSize: 5 * 1024 * 1024, SendContentMd5: true, ..Default::default() };
    c.PutObject(&(), "bucket", "big2", Cursor::new(data.clone()), data.len() as i64, opts).await.unwrap();
    let last_part = s3.fake.requests().into_iter().rev().find(|r| r.has_query("partNumber")).unwrap();
    assert!(last_part.header("content-md5").is_some());
}

#[tokio::test]
async fn failing_part_aborts_the_multipart_upload() {
    let s3 = MemS3::start().await;
    s3.state.lock().unwrap().fail_part = Some(2);
    let c = client(&s3.fake);
    let data = sample(11 * 1024 * 1024);
    let opts = PutObjectOptions { PartSize: 5 * 1024 * 1024, ..Default::default() };
    let e = c.PutObject(&(), "bucket", "big", Cursor::new(data.clone()), data.len() as i64, opts).await.unwrap_err();
    assert_eq!(ToErrorResponse(&e).Code, "InvalidPart");
    assert_eq!(s3.state.lock().unwrap().aborted, vec!["upload-1".to_string()]);
    assert!(s3.get("bucket/big").is_none());
    // a failing initiate is reported as is
    let broken = constant(Resp::error(403, "AccessDenied", "denied")).await;
    let e = client(&broken).PutObject(&(), "bucket", "big", Cursor::new(vec![0u8; 16]), 11 * 1024 * 1024, PutObjectOptions { PartSize: 5 * 1024 * 1024, ..Default::default() }).await.unwrap_err();
    assert_eq!(ToErrorResponse(&e).Code, "AccessDenied");
}

#[tokio::test]
async fn unknown_size_upload_is_always_multipart() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let data = sample(11 * 1024 * 1024);
    let info = c.PutObject(&(), "bucket", "stream", Cursor::new(data.clone()), -1, PutObjectOptions { PartSize: 5 * 1024 * 1024, ..Default::default() }).await.unwrap();
    assert_eq!(info.Size, data.len() as i64);
    assert!(s3.get("bucket/stream").unwrap() == data);
    // empty stream: one empty part
    let info = c.PutObject(&(), "bucket", "empty", Cursor::new(Vec::<u8>::new()), -1, PutObjectOptions::default()).await.unwrap();
    assert_eq!(info.Size, 0);
    assert_eq!(s3.get("bucket/empty").unwrap(), b"");
    // exactly one part worth of data
    let one = sample(5 * 1024 * 1024);
    c.PutObject(&(), "bucket", "one", Cursor::new(one.clone()), -1, PutObjectOptions { PartSize: 5 * 1024 * 1024, ..Default::default() }).await.unwrap();
    assert!(s3.get("bucket/one").unwrap() == one);
    // checksum + sse travel with every part
    let small = sample(1000);
    let opts = PutObjectOptions { Checksum: ChecksumSHA256, SendContentMd5: true, ServerSideEncryption: Some(encrypt::NewSSE()), ..Default::default() };
    c.PutObject(&(), "bucket", "chk", Cursor::new(small.clone()), -1, opts).await.unwrap();
    let part = s3.fake.requests().into_iter().find(|r| r.q("partNumber") == Some("1") && r.header("x-amz-checksum-sha256").is_some()).unwrap();
    assert_eq!(part.header("x-amz-server-side-encryption"), Some("AES256"));
    assert!(part.header("content-md5").is_some());
}

#[tokio::test]
async fn replicated_multipart_validates_the_source_version_id() {
    let s3 = MemS3::start().await;
    let c = core(&s3.fake);
    let bad = PutObjectOptions { Internal: s3lite_s3client::AdvancedPutOptions { SourceVersionID: "not-a-uuid".into(), ..Default::default() }, ..Default::default() };
    let e = c.NewMultipartUpload(&(), "bucket", "o", bad.clone()).await.unwrap_err();
    assert!(ToErrorResponse(&e).Message.contains("invalid versionId"), "{}", e);
    let e = client(&s3.fake).PutObject(&(), "bucket", "o", Cursor::new(Vec::<u8>::new()), -1, bad).await.unwrap_err();
    assert_eq!(ToErrorResponse(&e).Code, "InvalidArgument");
    for v in ["null", "6f1d8f44-2a1f-4a6e-9c8c-0d6a3c1c8a11"] {
        let ok = PutObjectOptions { Internal: s3lite_s3client::AdvancedPutOptions { SourceVersionID: v.into(), ..Default::default() }, ..Default::default() };
        c.NewMultipartUpload(&(), "bucket", "o", ok).await.unwrap();
        assert_eq!(s3.fake.last().q("versionId"), Some(v));
    }
}

#[tokio::test]
async fn initiate_without_upload_id_is_an_error() {
    let fake = constant(Resp::xml(200, "<InitiateMultipartUploadResult/>")).await;
    let e = core(&fake).NewMultipartUpload(&(), "bucket", "o", PutObjectOptions::default()).await.unwrap_err();
    assert_eq!(ToErrorResponse(&e).Code, "InternalError");
}

#[tokio::test]
async fn core_multipart_primitives() {
    let s3 = MemS3::start().await;
    let core = s3lite_s3client::NewCore(&s3.fake.host(), s3lite_s3client::Options::<()> { Creds: s3lite_s3client::credentials::NewStaticV4(AK, SK, ""), Region: "us-east-1".into(), ..Default::default() }).unwrap();
    let id = core.NewMultipartUpload(&(), "bucket", "o", PutObjectOptions::default()).await.unwrap();
    let p1 = core.PutObjectPart(&(), "bucket", "o", &id, 1, Cursor::new(b"hello ".to_vec()), 6, PutObjectPartOptions::default()).await.unwrap();
    assert_eq!((p1.PartNumber, p1.Size), (1, 6));
    assert_eq!(p1.ETag, md5_hex(b"hello "));
    // unknown size is buffered
    let p2 = core
        .PutObjectPart(&(), "bucket", "o", &id, 2, Cursor::new(b"world".to_vec()), -1, PutObjectPartOptions { Md5Base64: s3lite_s3client::s3utils::SumMD5Base64(b"world"), ..Default::default() })
        .await
        .unwrap();
    assert_eq!(p2.Size, 5);
    assert!(s3.fake.last().header("content-md5").is_some());
    // part options: sse, custom headers, unsigned
    let mut custom = s3lite_s3client::Header::default();
    custom.Set("x-amz-meta-part", "yes");
    let p3 = core
        .PutObjectPart(&(), "bucket", "o", &id, 3, Cursor::new(b"!".to_vec()), 1, PutObjectPartOptions { SSE: Some(encrypt::NewSSE()), CustomHeader: custom, DisableContentSha256: true, ..Default::default() })
        .await
        .unwrap();
    let last = s3.fake.last();
    assert_eq!((last.header("x-amz-meta-part"), last.header("x-amz-server-side-encryption"), last.header("x-amz-content-sha256")), (Some("yes"), Some("AES256"), Some("UNSIGNED-PAYLOAD")));
    let listed = core.ListObjectParts(&(), "bucket", "o", &id, 0, 0).await.unwrap();
    assert_eq!(listed.iter().map(|p| (p.PartNumber, p.Size)).collect::<Vec<_>>(), vec![(1, 6), (2, 5), (3, 1)]);
    assert_eq!(listed[0].ETag, md5_hex(b"hello "));
    assert_eq!(listed[0].LastModified.timestamp(), 1704164645);
    let done = core
        .CompleteMultipartUpload(
            &(),
            "bucket",
            "o",
            &id,
            vec![
                CompletePart { PartNumber: 2, ETag: p2.ETag.clone(), ChecksumSHA256: "cs".into(), ..Default::default() },
                CompletePart { PartNumber: 3, ETag: p3.ETag.clone(), ..Default::default() },
                CompletePart { PartNumber: 1, ETag: p1.ETag.clone(), ChecksumCRC32: "a".into(), ChecksumCRC32C: "b".into(), ChecksumSHA1: "c".into(), ChecksumCRC64NVME: "d".into(), ..Default::default() },
            ],
            PutObjectOptions { UserMetadata: [("k".to_string(), "v".to_string())].into(), ..Default::default() },
        )
        .await
        .unwrap();
    assert_eq!(s3.get("bucket/o").unwrap(), b"hello world!");
    assert!(done.ETag.ends_with("-3"));
    let body = s3.fake.last().body_str();
    assert!(body.find("<PartNumber>1</PartNumber>").unwrap() < body.find("<PartNumber>2</PartNumber>").unwrap(), "parts are sorted: {}", body);
    for part in ["<ChecksumSHA256>cs</ChecksumSHA256>", "<ChecksumCRC32>a</ChecksumCRC32>", "<ChecksumCRC32C>b</ChecksumCRC32C>", "<ChecksumSHA1>c</ChecksumSHA1>", "<ChecksumCRC64NVME>d</ChecksumCRC64NVME>"] {
        assert!(body.contains(part), "{}", part);
    }
    assert_eq!(s3.fake.last().header("x-amz-meta-k"), Some("v"));
    // abort
    let id2 = core.NewMultipartUpload(&(), "bucket", "o2", PutObjectOptions::default()).await.unwrap();
    core.AbortMultipartUpload(&(), "bucket", "o2", &id2).await.unwrap();
    assert_eq!(s3.state.lock().unwrap().aborted, vec![id2]);
    // argument errors
    let r = || Cursor::new(Vec::<u8>::new());
    assert!(core.PutObjectPart(&(), "bucket", "o", &id, 0, r(), 0, Default::default()).await.unwrap_err().to_string().contains("Part number"));
    assert!(core.PutObjectPart(&(), "bucket", "o", "", 1, r(), 0, Default::default()).await.unwrap_err().to_string().contains("UploadID"));
    assert!(core.PutObjectPart(&(), "x", "o", &id, 1, r(), 0, Default::default()).await.is_err());
    assert!(core.PutObjectPart(&(), "bucket", "", &id, 1, r(), 0, Default::default()).await.is_err());
    assert!(core.ListObjectParts(&(), "bucket", "o", "", 0, 0).await.unwrap_err().to_string().contains("UploadID"));
    assert!(core.ListObjectParts(&(), "x", "o", "u", 0, 0).await.is_err());
    assert!(core.ListObjectParts(&(), "bucket", "", "u", 0, 0).await.is_err());
    assert!(core.AbortMultipartUpload(&(), "bucket", "o", "").await.unwrap_err().to_string().contains("UploadID"));
    assert!(core.AbortMultipartUpload(&(), "x", "o", "u").await.is_err());
    assert!(core.AbortMultipartUpload(&(), "bucket", "", "u").await.is_err());
    assert!(core.CompleteMultipartUpload(&(), "x", "o", "u", vec![], Default::default()).await.is_err());
    assert!(core.CompleteMultipartUpload(&(), "bucket", "", "u", vec![], Default::default()).await.is_err());
    assert!(core.NewMultipartUpload(&(), "x", "o", Default::default()).await.is_err());
    assert!(core.NewMultipartUpload(&(), "bucket", "", Default::default()).await.is_err());
    assert_eq!(ToErrorResponse(&core.CompleteMultipartUpload(&(), "bucket", "o", "nope", vec![], Default::default()).await.unwrap_err()).Code, "NoSuchUpload");
}

#[tokio::test]
async fn list_parts_follows_pagination_unless_limited() {
    let fake = Fake::start(|r| match r.q("part-number-marker") {
        None => Resp::xml(200, "<ListPartsResult><IsTruncated>true</IsTruncated><NextPartNumberMarker>1</NextPartNumberMarker><Part><PartNumber>1</PartNumber><ETag>&quot;a&quot;</ETag><Size>1</Size><ChecksumCRC32>x</ChecksumCRC32><ChecksumCRC32C>x</ChecksumCRC32C><ChecksumSHA1>x</ChecksumSHA1><ChecksumSHA256>x</ChecksumSHA256><ChecksumCRC64NVME>x</ChecksumCRC64NVME></Part></ListPartsResult>"),
        Some("1") => Resp::xml(200, "<ListPartsResult><IsTruncated>true</IsTruncated><NextPartNumberMarker>0</NextPartNumberMarker><Part><PartNumber>2</PartNumber><ETag>&quot;b&quot;</ETag><Size>2</Size></Part></ListPartsResult>"),
        _ => Resp::xml(200, "<ListPartsResult/>"),
    })
    .await;
    let core = s3lite_s3client::NewCore(&fake.host(), s3lite_s3client::Options::<()> { Creds: s3lite_s3client::credentials::NewStaticV4(AK, SK, ""), Region: "us-east-1".into(), ..Default::default() }).unwrap();
    let all = core.ListObjectParts(&(), "bucket", "o", "u", 0, 0).await.unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].ChecksumCRC64NVME, "x");
    assert_eq!(fake.count(), 2);
    // with maxParts the caller pages itself
    let limited = core.ListObjectParts(&(), "bucket", "o", "u", 0, 1).await.unwrap();
    assert_eq!(limited.len(), 1);
    assert_eq!(fake.last().q("max-parts"), Some("1"));
    let from = core.ListObjectParts(&(), "bucket", "o", "u", 1, 1).await.unwrap();
    assert_eq!(from[0].PartNumber, 2);
}

#[tokio::test]
async fn core_put_object_takes_digests_from_the_caller() {
    let s3 = MemS3::start().await;
    let core = s3lite_s3client::NewCore(&s3.fake.host(), s3lite_s3client::Options::<()> { Creds: s3lite_s3client::credentials::NewStaticV4(AK, SK, ""), Region: "us-east-1".into(), ..Default::default() }).unwrap();
    let data = b"core put".to_vec();
    let md5 = s3lite_s3client::s3utils::SumMD5Base64(&data);
    let sha = s3lite_s3client::s3utils::SumSHA256Hex(&data);
    core.PutObject(&(), "bucket", "o", Cursor::new(data.clone()), data.len() as i64, &md5, &sha, PutObjectOptions::default()).await.unwrap();
    let r = s3.fake.last();
    assert_eq!((r.header("content-md5"), r.header("x-amz-content-sha256")), (Some(md5.as_str()), Some(sha.as_str())));
    assert_eq!(s3.get("bucket/o").unwrap(), data);
    assert!(core.PutObject(&(), "x", "o", Cursor::new(vec![]), 0, "", "", PutObjectOptions::default()).await.is_err());
    assert!(core.PutObject(&(), "bucket", "", Cursor::new(vec![]), 0, "", "", PutObjectOptions::default()).await.is_err());
}

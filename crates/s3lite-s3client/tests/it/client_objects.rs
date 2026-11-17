//! Object calls: stat, get (lazy reader, ranges, seeking), remove, copy, tagging, retention.
use s3lite_time::Timestamp;
use crate::common::*;
use crate::fake::{Fake, Resp};
use crate::memstore::MemS3;
use s3lite_s3client::{CopyPartArgs, ObjectRef, ObjectRetention};
use s3lite_s3client::{encrypt, tags, CopySrcOptions, GetObjectOptions, LegalHoldStatus, PutObjectOptions, RemoveObjectOptions, RetentionMode, ToErrorResponse};
use tokio::io::AsyncReadExt;

fn sample(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i % 251) as u8).collect()
}

#[tokio::test]
async fn stat_object_maps_response_headers() {
    let fake = constant(
        Resp::ok()
            .header("Content-Length", "11")
            .header("ETag", "\"abc123\"")
            .header("Last-Modified", "Tue, 02 Jan 2024 03:04:05 GMT")
            .header("Content-Type", "text/plain ")
            .header("Expires", "Wed, 03 Jan 2024 03:04:05 GMT")
            .header("x-amz-version-id", "v7")
            .header("x-amz-delete-marker", "true")
            .header("x-amz-replication-status", "COMPLETE")
            .header("x-minio-replication-ready", "true")
            .header("x-amz-storage-class", "GLACIER")
            .header("x-amz-expiration", "expiry-date=\"Fri, 21 Dec 2012 00:00:00 GMT\", rule-id=\"rule1\"")
            .header("x-amz-meta-Color", "blue")
            .header("x-amz-tagging", "a=1&b=2")
            .header("x-amz-tagging-count", "2")
            .header("x-amz-restore", "ongoing-request=\"true\", expiry-date=\"Fri, 21 Dec 2012 00:00:00 GMT\"")
            .header("x-amz-checksum-crc32", "c1")
            .header("x-amz-checksum-crc32c", "c2")
            .header("x-amz-checksum-sha1", "c3")
            .header("x-amz-checksum-sha256", "c4")
            .header("x-amz-checksum-crc64nvme", "c5")
            .header("x-amz-checksum-type", "FULL_OBJECT"),
    )
    .await;
    let c = client(&fake);
    let i = c.StatObject(&(), "bucket", "dir/o.txt", GetObjectOptions::default()).await.unwrap();
    assert_eq!(fake.last().method, "HEAD");
    assert_eq!(fake.last().path, "/bucket/dir/o.txt");
    assert_eq!((i.ETag.as_str(), i.Key.as_str(), i.Size, i.ContentType.as_str()), ("abc123", "dir/o.txt", 11, "text/plain"));
    assert_eq!(i.LastModified.timestamp(), 1704164645);
    assert_eq!(i.Expires.timestamp(), 1704251045);
    assert_eq!((i.VersionID.as_str(), i.IsDeleteMarker, i.ReplicationStatus.as_str(), i.ReplicationReady, i.StorageClass.as_str()), ("v7", true, "COMPLETE", true, "GLACIER"));
    assert_eq!((i.ExpirationRuleID.as_str(), i.Expiration.timestamp()), ("rule1", 1356048000));
    assert_eq!(i.UserMetadata.get("Color").map(String::as_str), Some("blue"));
    assert_eq!(i.Metadata.get("X-Amz-Meta-Color").unwrap(), &vec!["blue".to_string()]);
    assert_eq!(i.UserTags.get("b").map(String::as_str), Some("2"));
    assert_eq!(i.UserTagCount, 2);
    let r = i.Restore.as_ref().unwrap();
    assert!(r.OngoingRestore);
    assert_eq!(r.ExpiryTime.timestamp(), 1356048000);
    assert_eq!((i.ChecksumCRC32.as_str(), i.ChecksumCRC32C.as_str(), i.ChecksumSHA1.as_str(), i.ChecksumSHA256.as_str(), i.ChecksumCRC64NVME.as_str(), i.ChecksumMode.as_str()), ("c1", "c2", "c3", "c4", "c5", "FULL_OBJECT"));
    // the low level Core entry point behaves the same
    let core = s3lite_s3client::NewCore(&fake.host(), s3lite_s3client::Options::<()> { Region: "us-east-1".into(), ..Default::default() }).unwrap();
    assert_eq!(core.StatObject(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap().Size, 11);
}

#[tokio::test]
async fn stat_object_rejects_malformed_responses_and_errors() {
    let bad_len = constant(Resp::ok().header("Content-Length", "11").header("Last-Modified", "not a date")).await;
    let e = client(&bad_len).StatObject(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap_err();
    let er = ToErrorResponse(&e);
    assert_eq!(er.Code, "InternalError");
    assert!(er.Message.contains("Last-Modified time format is invalid"), "{}", er.Message);
    let missing = constant(Resp::new(404)).await;
    let e = client(&missing).StatObject(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap_err();
    let er = ToErrorResponse(&e);
    assert_eq!((er.Code.as_str(), er.Key.as_str(), er.BucketName.as_str(), er.StatusCode), ("NoSuchKey", "o", "bucket", 404));
    let c = client(&missing);
    assert_eq!(ToErrorResponse(&c.StatObject(&(), "x", "o", GetObjectOptions::default()).await.unwrap_err()).Code, "InvalidBucketName");
    assert_eq!(ToErrorResponse(&c.StatObject(&(), "bucket", "", GetObjectOptions::default()).await.unwrap_err()).Code, "NoSuchKey");
}

#[tokio::test]
async fn stat_object_partial_returns_what_the_failed_response_carries() {
    let fake = Fake::start(|r| match r.q("versionId") {
        Some("dm") => Resp::new(405).header("x-amz-delete-marker", "true").header("x-amz-version-id", "dm"),
        Some("gone") => Resp::new(404).header("x-amz-version-id", "gone").header("x-minio-replication-ready", "true"),
        Some("bad") => Resp::ok().header("Content-Length", "1").header("Last-Modified", "garbage"),
        _ => Resp::ok().header("Content-Length", "3").header("ETag", "\"e\""),
    })
    .await;
    let c = client(&fake);
    let (i, e) = c.StatObjectPartial(&(), "bucket", "o", GetObjectOptions::default()).await;
    assert!(e.is_none());
    assert_eq!((i.ETag.as_str(), i.Size), ("e", 3));
    let (i, e) = c.StatObjectPartial(&(), "bucket", "o", GetObjectOptions { VersionID: "dm".into(), ..Default::default() }).await;
    assert_eq!(ToErrorResponse(&e.unwrap()).Code, "MethodNotAllowed");
    assert!(i.IsDeleteMarker);
    assert_eq!(i.VersionID, "dm");
    let (i, e) = c.StatObjectPartial(&(), "bucket", "o", GetObjectOptions { VersionID: "gone".into(), ..Default::default() }).await;
    assert_eq!(ToErrorResponse(&e.unwrap()).Code, "NoSuchKey");
    assert!(i.ReplicationReady);
    let (_, e) = c.StatObjectPartial(&(), "bucket", "o", GetObjectOptions { VersionID: "bad".into(), ..Default::default() }).await;
    assert!(e.is_some());
    let (_, e) = c.StatObjectPartial(&(), "x", "o", GetObjectOptions::default()).await;
    assert!(e.is_some());
    let (_, e) = c.StatObjectPartial(&(), "bucket", "", GetObjectOptions::default()).await;
    assert!(e.is_some());
    // a transport failure
    let down = Fake::start(|_| Resp::hang_up()).await;
    let (_, e) = client(&down).StatObjectPartial(&(), "bucket", "o", GetObjectOptions::default()).await;
    assert!(e.is_some());
}

#[tokio::test]
async fn get_options_become_request_parameters_and_headers() {
    let fake = constant(Resp::ok().header("Content-Length", "0")).await;
    let c = client(&fake);
    let mut o = GetObjectOptions { VersionID: "v1".into(), PartNumber: 3, Checksum: true, ..Default::default() };
    o.SetReqParam("response-content-type", "text/x");
    o.AddReqParam("extra", "1");
    o.AddReqParam("extra", "2");
    o.SetMatchETag("abc").unwrap();
    o.Internal.ReplicationDeleteMarker = true;
    o.Internal.IsReplicationReadyForDeleteMarker = true;
    o.Internal.ReplicationProxyRequest = "true".into();
    o.ServerSideEncryption = Some(encrypt::NewSSEC(&[9u8; 32]).unwrap());
    c.StatObject(&(), "bucket", "o", o).await.unwrap();
    let r = fake.last();
    assert_eq!((r.q("versionId"), r.q("partNumber"), r.q("response-content-type")), (Some("v1"), Some("3"), Some("text/x")));
    assert_eq!(r.query.iter().filter(|(k, _)| k == "extra").count(), 2);
    assert_eq!(r.header("if-match"), Some("\"abc\""));
    assert_eq!(r.header("x-amz-checksum-mode"), Some("ENABLED"));
    assert_eq!(r.header("x-minio-source-deletemarker"), Some("true"));
    assert_eq!(r.header("x-minio-check-replication-ready"), Some("true"));
    assert_eq!(r.header("x-minio-source-proxy-request"), Some("true"));
    assert!(r.header("x-amz-server-side-encryption-customer-key").is_some());
}

#[test]
fn get_option_helpers_validate_ranges_and_times() {
    let mut o = GetObjectOptions::default();
    o.SetRange(0, -5).unwrap();
    assert_eq!(o.headers["Range"], "bytes=-5");
    o.SetRange(7, 0).unwrap();
    assert_eq!(o.headers["Range"], "bytes=7-");
    o.SetRange(2, 9).unwrap();
    assert_eq!(o.headers["Range"], "bytes=2-9");
    o.SetRange(0, 0).unwrap();
    assert_eq!(o.headers["Range"], "bytes=0-0");
    for (s, e) in [(5, 3), (-1, 4), (-3, -2), (3, -1)] {
        let err = o.SetRange(s, e).unwrap_err();
        let er = ToErrorResponse(&err);
        assert_eq!((er.Code.as_str(), er.StatusCode), ("InvalidRange", 416), "{s}-{e}");
    }
    assert!(o.SetModified(Timestamp::default()).is_err());
    assert!(o.SetUnmodified(Timestamp::default()).is_err());
    let t = Timestamp(chrono::DateTime::parse_from_rfc3339("2024-01-02T03:04:05Z").unwrap().with_timezone(&chrono::Utc));
    o.SetModified(t).unwrap();
    o.SetUnmodified(t).unwrap();
    o.SetMatchETagExcept("zz").unwrap();
    assert_eq!(o.headers["If-Modified-Since"], "Tue, 02 Jan 2024 03:04:05 GMT");
    assert_eq!(o.headers["If-Unmodified-Since"], "Tue, 02 Jan 2024 03:04:05 GMT");
    assert_eq!(o.headers["If-None-Match"], "\"zz\"");
    let h = o.Header();
    assert_eq!(h["Range"], vec!["bytes=0-0".to_string()]);
}

#[tokio::test]
async fn reading_an_object_streams_the_whole_body() {
    let s3 = MemS3::start().await;
    let data = sample(300_000);
    s3.put("bucket/big.bin", &data);
    let c = client(&s3.fake);
    let mut obj = c.GetObject(&(), "bucket", "big.bin", GetObjectOptions::default()).await.unwrap();
    assert_eq!(s3.fake.count(), 0, "GetObject is lazy");
    let mut got = Vec::new();
    obj.read_to_end(&mut got).await.unwrap();
    assert_eq!(got, data);
    let stat = obj.Stat().await.unwrap();
    assert_eq!(stat.Size, 300_000);
    assert_eq!(s3.fake.requests().iter().filter(|r| r.method == "GET").count(), 1, "one GET serves the whole read");
    // reading again at EOF yields nothing
    let mut buf = [0u8; 8];
    assert_eq!(obj.Read(&mut buf).await.unwrap(), 0);
    obj.Close().unwrap();
    assert!(obj.Close().is_err());
    assert!(obj.Read(&mut buf).await.is_err());
    assert!(obj.Stat().await.is_err());
    assert!(obj.ReadAt(&mut buf, 0).await.is_err());
    assert!(obj.Seek(0, 0).await.is_err());
    assert_eq!(format!("{obj:?}"), "Object{..}");
}

#[tokio::test]
async fn seek_and_read_at_use_range_requests() {
    let s3 = MemS3::start().await;
    let data = sample(1000);
    s3.put("bucket/o", &data);
    let c = client(&s3.fake);
    let mut obj = c.GetObject(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap();
    // whence 2 needs the size: one HEAD
    assert_eq!(obj.Seek(-100, 2).await.unwrap(), 900);
    assert_eq!(s3.fake.last().method, "HEAD");
    let mut tail = Vec::new();
    obj.read_to_end(&mut tail).await.unwrap();
    assert_eq!(tail, &data[900..]);
    assert_eq!(s3.fake.last().header("range"), Some("bytes=900-"));
    // relative and absolute seeks
    assert_eq!(obj.Seek(10, 0).await.unwrap(), 10);
    assert_eq!(obj.Seek(5, 1).await.unwrap(), 15);
    assert_eq!(obj.Seek(15, 0).await.unwrap(), 15, "seeking to the current offset keeps the stream");
    let mut four = [0u8; 4];
    assert_eq!(obj.Read(&mut four).await.unwrap(), 4);
    assert_eq!(&four, &data[15..19]);
    // errors
    assert!(obj.Seek(-1, 0).await.unwrap_err().to_string().contains("negative offset"));
    assert!(obj.Seek(5000, 0).await.unwrap_err().to_string().contains("beyond the end"));
    assert!(obj.Seek(0, 9).await.unwrap_err().to_string().contains("invalid whence"));
    // positional reads do not move the cursor
    let mut mid = [0u8; 10];
    assert_eq!(obj.ReadAt(&mut mid, 100).await.unwrap(), 10);
    assert_eq!(&mid, &data[100..110]);
    assert_eq!(s3.fake.last().header("range"), Some("bytes=100-109"));
    assert_eq!(obj.ReadAt(&mut [], 0).await.unwrap(), 0);
    assert!(obj.ReadAt(&mut mid, -1).await.is_err());
    assert_eq!(obj.ReadAt(&mut mid, 995).await.unwrap(), 5, "short read at the end");
    assert_eq!(obj.ReadAt(&mut mid, 5000).await.unwrap(), 0, "InvalidRange reads as EOF");
}

#[tokio::test]
async fn lazy_read_errors_surface_as_io_errors() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let mut obj = c.GetObject(&(), "bucket", "missing", GetObjectOptions::default()).await.unwrap();
    let mut buf = [0u8; 4];
    let e = obj.Read(&mut buf).await.unwrap_err();
    assert!(e.to_string().contains("The specified key does not exist"), "{}", e);
    assert!(obj.Stat().await.is_err());
    assert!(c.GetObject(&(), "x", "o", GetObjectOptions::default()).await.is_err());
    assert!(c.GetObject(&(), "bucket", "", GetObjectOptions::default()).await.is_err());
    // an object returned by the low level client cannot seek and has no positional read
    let core = s3lite_s3client::NewCore(&s3.fake.host(), s3lite_s3client::Options::<()> { Creds: s3lite_s3client::credentials::NewStaticV4(AK, SK, ""), Region: "us-east-1".into(), ..Default::default() }).unwrap();
    s3.put("bucket/o", b"hello world");
    let (mut body, info, headers) = core.GetObject(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap();
    assert_eq!(info.Size, 11);
    assert!(!headers.Get("Etag").is_empty());
    assert_eq!(body.Stat().await.unwrap().Size, 11);
    assert!(body.Seek(3, 0).await.unwrap_err().to_string().contains("not seekable"));
    assert_eq!(body.Seek(0, 0).await.unwrap(), 0);
    assert!(body.ReadAt(&mut buf, 0).await.is_err());
    let mut all = String::new();
    body.read_to_string(&mut all).await.unwrap();
    assert_eq!(all, "hello world");
    assert!(core.GetObject(&(), "bucket", "nothing", GetObjectOptions::default()).await.is_err());
    assert!(core.GetObject(&(), "x", "o", GetObjectOptions::default()).await.is_err());
    assert!(core.GetObject(&(), "bucket", "", GetObjectOptions::default()).await.is_err());
}

#[test]
fn blocking_reads_need_a_multi_thread_runtime() {
    let fake_rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let s3 = fake_rt.block_on(MemS3::start());
    s3.put("bucket/o", b"blocking");
    let c = client(&s3.fake);
    // no runtime at all
    let mut obj = fake_rt.block_on(c.GetObject(&(), "bucket", "o", GetObjectOptions::default())).unwrap();
    let mut buf = [0u8; 16];
    let e = std::io::Read::read(&mut obj, &mut buf).unwrap_err();
    assert!(e.to_string().contains("needs a tokio runtime"), "{}", e);
    // current-thread runtime
    let ct = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let e = ct.block_on(async { std::io::Read::read(&mut obj, &mut buf).unwrap_err() });
    assert!(e.to_string().contains("multi-thread runtime"), "{}", e);
    // multi-thread runtime
    let n = fake_rt.block_on(async { std::io::Read::read(&mut obj, &mut buf).unwrap() });
    assert_eq!(&buf[..n], b"blocking");
}

#[tokio::test]
async fn remove_object_sends_options_as_headers() {
    let fake = constant(Resp::new(204)).await;
    let c = client(&fake);
    c.RemoveObject(&(), "bucket", "dir/o", RemoveObjectOptions::default()).await.unwrap();
    let r = fake.last();
    assert_eq!((r.method.as_str(), r.path.as_str()), ("DELETE", "/bucket/dir/o"));
    assert!(r.query.is_empty());
    let mut o = RemoveObjectOptions { VersionID: "v9".into(), GovernanceBypass: true, ForceDelete: true, ..Default::default() };
    o.Internal.ReplicationDeleteMarker = true;
    o.Internal.ReplicationStatus = s3lite_s3client::ReplicationStatusPending;
    o.Internal.ReplicationRequest = true;
    o.Internal.ReplicationValidityCheck = true;
    o.Internal.ReplicationMTime = Timestamp(chrono::DateTime::parse_from_rfc3339("2024-01-02T03:04:05Z").unwrap().with_timezone(&chrono::Utc));
    c.RemoveObject(&(), "bucket", "o", o).await.unwrap();
    let r = fake.last();
    assert_eq!(r.q("versionId"), Some("v9"));
    assert_eq!(r.header("x-amz-bypass-governance-retention"), Some("true"));
    assert_eq!(r.header("x-minio-force-delete"), Some("true"));
    assert_eq!(r.header("x-minio-source-deletemarker"), Some("true"));
    assert_eq!(r.header("x-amz-replication-status"), Some("PENDING"));
    assert_eq!(r.header("x-minio-source-replication-request"), Some("true"));
    assert_eq!(r.header("x-minio-source-replication-check"), Some("true"));
    assert_eq!(r.header("x-minio-source-mtime"), Some("2024-01-02T03:04:05Z"));
    assert!(c.RemoveObject(&(), "x", "o", RemoveObjectOptions::default()).await.is_err());
    assert!(c.RemoveObject(&(), "bucket", "", RemoveObjectOptions::default()).await.is_err());
}

#[tokio::test]
async fn copy_object_server_side() {
    let s3 = MemS3::start().await;
    s3.put("src/a b.txt", b"payload");
    let c = core(&s3.fake);
    let mut meta = std::collections::HashMap::new();
    meta.insert("x-amz-metadata-directive".to_string(), "REPLACE".to_string());
    let mut dst = PutObjectOptions::default();
    dst.UserTags.insert("t".into(), "1".into());
    dst.ServerSideEncryption = Some(encrypt::NewSSE());
    dst.Internal.SourceETag = "src-etag".into();
    dst.Internal.ReplicationRequest = true;
    dst.Internal.ReplicationValidityCheck = true;
    dst.Internal.ReplicationStatus = s3lite_s3client::ReplicationStatusReplica;
    let t = Timestamp(chrono::DateTime::parse_from_rfc3339("2024-01-02T03:04:05Z").unwrap().with_timezone(&chrono::Utc));
    dst.Internal.SourceMTime = t;
    dst.Internal.LegalholdTimestamp = t;
    dst.Internal.RetentionTimestamp = t;
    dst.Internal.TaggingTimestamp = t;
    dst.Internal.SourceVersionID = "sv".into();
    let src = CopySrcOptions {
        VersionID: "sv".into(),
        MatchETag: "m".into(),
        NoMatchETag: "n".into(),
        MatchModifiedSince: Some(t),
        MatchUnmodifiedSince: Some(t),
        MatchRange: true,
        Start: 1,
        End: 3,
        Encryption: Some(encrypt::SSECopy(encrypt::NewSSEC(&[4u8; 32]).unwrap())),
        ..Default::default()
    };
    let info = c.CopyObject(&(), "src", "a b.txt", "dst", "copy.txt", meta, src, dst).await.unwrap();
    assert_eq!(info.Key, "copy.txt");
    assert_eq!(info.ETag, crate::memstore::md5_hex(b"payload"));
    assert_eq!(info.VersionID, "v-copy");
    assert_eq!(info.LastModified.timestamp(), 1704164645);
    let r = s3.fake.last();
    assert_eq!(r.header("x-amz-copy-source"), Some("src/a%20b.txt?versionId=sv"));
    assert_eq!(r.header("x-amz-copy-source-if-match"), Some("m"));
    assert_eq!(r.header("x-amz-copy-source-if-none-match"), Some("n"));
    assert_eq!(r.header("x-amz-copy-source-if-modified-since"), Some("Tue, 02 Jan 2024 03:04:05 GMT"));
    assert_eq!(r.header("x-amz-copy-source-if-unmodified-since"), Some("Tue, 02 Jan 2024 03:04:05 GMT"));
    assert_eq!(r.header("x-amz-copy-source-range"), Some("bytes=1-3"));
    assert!(r.header("x-amz-copy-source-server-side-encryption-customer-key").is_some());
    assert_eq!(r.header("x-amz-metadata-directive"), Some("REPLACE"));
    assert_eq!(r.header("x-amz-tagging"), Some("t=1"));
    assert_eq!(r.header("x-amz-server-side-encryption"), Some("AES256"));
    assert_eq!(r.header("x-minio-source-etag"), Some("src-etag"));
    assert_eq!(r.header("x-amz-replication-status"), Some("REPLICA"));
    for h in ["x-minio-source-mtime", "x-minio-source-replication-legalhold-timestamp", "x-minio-source-replication-retention-timestamp", "x-minio-source-replication-tagging-timestamp", "x-minio-source-replication-request", "x-minio-source-replication-check"] {
        assert!(r.header(h).is_some(), "{}", h);
    }
    assert_eq!(r.q("versionId"), Some("sv"));
    assert_eq!(s3.get("dst/copy.txt").unwrap(), b"payload");
    // argument errors and a failing source
    let none = Default::default;
    assert!(c.CopyObject(&(), "x", "o", "dst", "o", none(), CopySrcOptions::default(), PutObjectOptions::default()).await.is_err());
    assert!(c.CopyObject(&(), "src", "", "dst", "o", none(), CopySrcOptions::default(), PutObjectOptions::default()).await.is_err());
    assert!(c.CopyObject(&(), "src", "o", "x", "o", none(), CopySrcOptions::default(), PutObjectOptions::default()).await.is_err());
    assert!(c.CopyObject(&(), "src", "o", "dst", "", none(), CopySrcOptions::default(), PutObjectOptions::default()).await.is_err());
    let e = c.CopyObject(&(), "src", "missing", "dst", "o", none(), CopySrcOptions::default(), PutObjectOptions::default()).await.unwrap_err();
    assert_eq!(ToErrorResponse(&e).Code, "NoSuchKey");
}

#[tokio::test]
async fn copy_reports_errors_delivered_in_a_200_response() {
    let fake = constant(Resp::xml(200, "<Error><Code>InternalError</Code><Message>mid copy failure</Message></Error>")).await;
    let c = core(&fake);
    let e = c.CopyObject(&(), "src", "o", "dst", "o", Default::default(), CopySrcOptions::default(), PutObjectOptions::default()).await.unwrap_err();
    let er = ToErrorResponse(&e);
    assert_eq!((er.Code.as_str(), er.Message.as_str(), er.StatusCode, er.Key.as_str()), ("InternalError", "mid copy failure", 200, "o"));
    let e = c.CopyObjectPart(&(), CopyPartArgs { src: ObjectRef::new("src", "o"), dest: ObjectRef::new("dst", "o"), uploadID: "up", partID: 1, startOffset: 0, length: 10, metadata: Default::default() }).await.unwrap_err();
    assert_eq!(ToErrorResponse(&e).Message, "mid copy failure");
}

#[tokio::test]
async fn copy_object_part_builds_the_range_and_parses_checksums() {
    let fake = constant(Resp::xml(200, "<CopyPartResult><ETag>&quot;pe&quot;</ETag><ChecksumCRC32>a</ChecksumCRC32><ChecksumCRC32C>b</ChecksumCRC32C><ChecksumSHA1>c</ChecksumSHA1><ChecksumSHA256>d</ChecksumSHA256><ChecksumCRC64NVME>e</ChecksumCRC64NVME></CopyPartResult>")).await;
    let c = core(&fake);
    let mut meta = std::collections::HashMap::new();
    meta.insert("x-extra".to_string(), "1".to_string());
    let p = c.CopyObjectPart(&(), CopyPartArgs { src: ObjectRef::new("src", "o"), dest: ObjectRef::new("dst", "o2"), uploadID: "up1", partID: 2, startOffset: 10, length: 5, metadata: meta }).await.unwrap();
    assert_eq!((p.PartNumber, p.ETag.as_str(), p.ChecksumCRC32.as_str(), p.ChecksumCRC32C.as_str(), p.ChecksumSHA1.as_str(), p.ChecksumSHA256.as_str(), p.ChecksumCRC64NVME.as_str()), (2, "pe", "a", "b", "c", "d", "e"));
    let r = fake.last();
    assert_eq!((r.q("partNumber"), r.q("uploadId")), (Some("2"), Some("up1")));
    assert_eq!(r.header("x-amz-copy-source"), Some("src/o"));
    assert_eq!(r.header("x-amz-copy-source-range"), Some("bytes=10-14"));
    assert_eq!(r.header("x-extra"), Some("1"));
    // a negative length copies the whole source
    c.CopyObjectPart(&(), CopyPartArgs { src: ObjectRef::new("src", "o"), dest: ObjectRef::new("dst", "o2"), uploadID: "up1", partID: 1, startOffset: 0, length: -1, metadata: Default::default() }).await.unwrap();
    assert!(fake.last().header("x-amz-copy-source-range").is_none());
    assert!(c.CopyObjectPart(&(), CopyPartArgs { src: ObjectRef::new("src", "o"), dest: ObjectRef::new("dst", "o2"), uploadID: "up1", partID: 0, startOffset: 0, length: 1, metadata: Default::default() }).await.unwrap_err().to_string().contains("Part number"));
    assert!(c.CopyObjectPart(&(), CopyPartArgs { src: ObjectRef::new("src", "o"), dest: ObjectRef::new("dst", "o2"), uploadID: "", partID: 1, startOffset: 0, length: 1, metadata: Default::default() }).await.unwrap_err().to_string().contains("UploadID"));
    assert!(c.CopyObjectPart(&(), CopyPartArgs { src: ObjectRef::new("src", "o"), dest: ObjectRef::new("dst", "o2"), uploadID: "u", partID: 1, startOffset: -1, length: 1, metadata: Default::default() }).await.unwrap_err().to_string().contains("startOffset"));
    for (sb, so, db, dob) in [("x", "o", "dst", "o"), ("src", "", "dst", "o"), ("src", "o", "x", "o"), ("src", "o", "dst", "")] {
        assert!(c.CopyObjectPart(&(), CopyPartArgs { src: ObjectRef::new(sb, so), dest: ObjectRef::new(db, dob), uploadID: "u", partID: 1, startOffset: 0, length: 1, metadata: Default::default() }).await.is_err());
    }
}

#[tokio::test]
async fn object_tagging_calls() {
    let fake = Fake::start(|r| {
        if r.method == "GET" {
            Resp::xml(200, "<Tagging><TagSet><Tag><Key>k</Key><Value>v</Value></Tag></TagSet></Tagging>")
        } else {
            Resp::new(204)
        }
    })
    .await;
    let c = client(&fake);
    let t = c.GetObjectTagging(&(), "bucket", "o", s3lite_s3client::GetObjectTaggingOptions { VersionID: "v".into(), Internal: s3lite_s3client::AdvancedObjectTaggingOptions { ReplicationProxyRequest: "yes".into() } }).await.unwrap();
    assert_eq!(t.ToMap().get("k").map(String::as_str), Some("v"));
    let r = fake.last();
    assert_eq!((r.q("tagging"), r.q("versionId"), r.header("x-minio-source-proxy-request")), (Some(""), Some("v"), Some("yes")));
    let new = tags::MapToObjectTags(&[("a".to_string(), "b".to_string())].into()).unwrap();
    c.PutObjectTagging(&(), "bucket", "o", &new, s3lite_s3client::PutObjectTaggingOptions { VersionID: "v2".into(), Internal: s3lite_s3client::AdvancedObjectTaggingOptions { ReplicationProxyRequest: "p".into() } }).await.unwrap();
    let r = fake.last();
    assert_eq!((r.method.as_str(), r.q("versionId"), r.header("x-minio-source-proxy-request")), ("PUT", Some("v2"), Some("p")));
    assert!(r.body_str().contains("<Key>a</Key><Value>b</Value>"));
    c.RemoveObjectTagging(&(), "bucket", "o", s3lite_s3client::RemoveObjectTaggingOptions { VersionID: "v3".into(), Internal: s3lite_s3client::AdvancedObjectTaggingOptions { ReplicationProxyRequest: "q".into() } }).await.unwrap();
    let r = fake.last();
    assert_eq!((r.method.as_str(), r.q("versionId"), r.header("x-minio-source-proxy-request")), ("DELETE", Some("v3"), Some("q")));
    // defaults carry no version or proxy header
    c.GetObjectTagging(&(), "bucket", "o", Default::default()).await.unwrap();
    assert!(fake.last().header("x-minio-source-proxy-request").is_none());
    c.PutObjectTagging(&(), "bucket", "o", &new, Default::default()).await.unwrap();
    c.RemoveObjectTagging(&(), "bucket", "o", Default::default()).await.unwrap();
    assert!(!fake.last().has_query("versionId"));
    for bad in [("x", "o"), ("bucket", "")] {
        assert!(c.GetObjectTagging(&(), bad.0, bad.1, Default::default()).await.is_err());
        assert!(c.PutObjectTagging(&(), bad.0, bad.1, &new, Default::default()).await.is_err());
        assert!(c.RemoveObjectTagging(&(), bad.0, bad.1, Default::default()).await.is_err());
    }
    let invalid = constant(Resp::ok().body(b"<Tagging><TagSet><Tag><Key>#</Key><Value>v</Value></Tag></TagSet></Tagging>")).await;
    assert!(client(&invalid).GetObjectTagging(&(), "bucket", "o", Default::default()).await.is_err());
}

#[tokio::test]
async fn retention_and_legal_hold() {
    let fake = Fake::start(|r| match (r.method.as_str(), r.has_query("retention")) {
        ("GET", true) => Resp::xml(200, "<Retention><Mode>COMPLIANCE</Mode><RetainUntilDate>2030-05-06T07:08:09.000Z</RetainUntilDate></Retention>"),
        ("GET", false) => Resp::xml(200, "<LegalHold><Status>ON</Status></LegalHold>"),
        _ => Resp::ok(),
    })
    .await;
    let c = client(&fake);
    let (mode, until) = c.GetObjectRetention(&(), "bucket", "o", "ver").await.unwrap();
    assert_eq!(mode, Some(RetentionMode::from("COMPLIANCE")));
    assert_eq!(until.unwrap().timestamp(), chrono::DateTime::parse_from_rfc3339("2030-05-06T07:08:09Z").unwrap().timestamp());
    assert_eq!(fake.last().q("versionId"), Some("ver"));
    let until = Timestamp(chrono::DateTime::parse_from_rfc3339("2030-05-06T07:08:09Z").unwrap().with_timezone(&chrono::Utc));
    c.PutObjectRetention(&(), "bucket", "o", ObjectRetention { versionID: "ver", mode: Some("GOVERNANCE".into()), retainUntil: Some(until), governanceBypass: true }).await.unwrap();
    let r = fake.last();
    assert!(r.body_str().contains("<Mode>GOVERNANCE</Mode><RetainUntilDate>2030-05-06T07:08:09Z</RetainUntilDate>"), "{}", r.body_str());
    assert_eq!((r.q("versionId"), r.header("x-amz-bypass-governance-retention")), (Some("ver"), Some("true")));
    c.PutObjectRetention(&(), "bucket", "o", ObjectRetention { versionID: "", mode: None, retainUntil: None, governanceBypass: false }).await.unwrap();
    assert!(!fake.last().body_str().contains("<Mode>"));
    assert!(!fake.last().has_query("versionId"));
    let st = c.GetObjectLegalHold(&(), "bucket", "o", "ver").await.unwrap();
    assert_eq!(st, Some(LegalHoldStatus::from("ON")));
    c.PutObjectLegalHold(&(), ObjectRef::new("bucket", "o"), "ver", &"OFF".into()).await.unwrap();
    assert!(fake.last().body_str().contains("<Status>OFF</Status>"));
    c.PutObjectLegalHold(&(), ObjectRef::new("bucket", "o"), "", &"ON".into()).await.unwrap();
    assert!(!fake.last().has_query("versionId"));
    assert_eq!(c.GetObjectLegalHold(&(), "bucket", "o", "").await.unwrap().is_some(), true);
    let empty = constant(Resp::xml(200, "<Retention/>")).await;
    let (m, t) = client(&empty).GetObjectRetention(&(), "bucket", "o", "").await.unwrap();
    assert!(m.is_none() && t.is_none());
    let nohold = constant(Resp::xml(200, "<LegalHold/>")).await;
    assert_eq!(client(&nohold).GetObjectLegalHold(&(), "bucket", "o", "").await.unwrap(), None);
    for bad in [("x", "o"), ("bucket", "")] {
        assert!(c.GetObjectRetention(&(), bad.0, bad.1, "").await.is_err());
        assert!(c.PutObjectRetention(&(), bad.0, bad.1, ObjectRetention { versionID: "", mode: None, retainUntil: None, governanceBypass: false }).await.is_err());
        assert!(c.GetObjectLegalHold(&(), bad.0, bad.1, "").await.is_err());
        assert!(c.PutObjectLegalHold(&(), ObjectRef::new(bad.0, bad.1), "", &"ON".into()).await.is_err());
    }
    assert!(RetentionMode::from("GOVERNANCE").IsValid() && !RetentionMode::from("x").IsValid());
    assert_eq!(RetentionMode::from("COMPLIANCE").String(), "COMPLIANCE");
    assert!(LegalHoldStatus::from("OFF").IsValid() && !LegalHoldStatus::from("x").IsValid());
    assert_eq!(LegalHoldStatus::from(&"ON".to_string()).String(), "ON");
    assert_eq!(&*s3lite_s3client::Governance, &RetentionMode::from("GOVERNANCE"));
    assert_eq!(&*s3lite_s3client::Compliance, &RetentionMode::from("COMPLIANCE"));
}

//! Object calls: stat, get (lazy reader, ranges, seeking), remove, copy, tagging, retention.
use s3lite_s3client::{CopyObjectOptions};
use s3lite_time::Timestamp;
use crate::common::*;
use crate::fake::{Fake, Resp};
use crate::memstore::MemS3;
use s3lite_s3client::{CopyPartArgs, ObjectRef, ObjectRetention};
use s3lite_s3client::{encrypt, tags, CopySrcOptions, GetObjectOptions, LegalHoldStatus, PutObjectOptions, RetentionMode, to_error_response};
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
    let i = c.stat_object(&(), "bucket", "dir/o.txt", GetObjectOptions::default()).await.unwrap();
    assert_eq!(fake.last().method, "HEAD");
    assert_eq!(fake.last().path, "/bucket/dir/o.txt");
    assert_eq!((i.e_tag.as_str(), i.key.as_str(), i.size, i.content_type.as_str()), ("abc123", "dir/o.txt", 11, "text/plain"));
    assert_eq!(i.last_modified.timestamp(), 1704164645);
    assert_eq!(i.expires.timestamp(), 1704251045);
    assert_eq!((i.version_id.as_str(), i.is_delete_marker, i.replication_status.as_str(), i.replication_ready, i.storage_class.as_str()), ("v7", true, "COMPLETE", true, "GLACIER"));
    assert_eq!((i.expiration_rule_id.as_str(), i.expiration.timestamp()), ("rule1", 1356048000));
    assert_eq!(i.user_metadata.get("Color").map(String::as_str), Some("blue"));
    assert_eq!(i.metadata.get("X-Amz-Meta-Color").unwrap(), &vec!["blue".to_string()]);
    assert_eq!(i.user_tags.get("b").map(String::as_str), Some("2"));
    assert_eq!(i.user_tag_count, 2);
    let r = i.restore.as_ref().unwrap();
    assert!(r.ongoing_restore);
    assert_eq!(r.expiry_time.timestamp(), 1356048000);
    assert_eq!((i.checksum_crc32.as_str(), i.checksum_crc32_c.as_str(), i.checksum_sha1.as_str(), i.checksum_sha256.as_str(), i.checksum_crc64_nvme.as_str(), i.checksum_mode.as_str()), ("c1", "c2", "c3", "c4", "c5", "FULL_OBJECT"));
    // the low level Core entry point behaves the same
    let core = s3lite_s3client::new_core(&fake.host(), s3lite_s3client::Options::<()> { region: "us-east-1".into(), ..Default::default() }).unwrap();
    assert_eq!(core.stat_object(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap().size, 11);
}

#[tokio::test]
async fn stat_object_rejects_malformed_responses_and_errors() {
    let bad_len = constant(Resp::ok().header("Content-Length", "11").header("Last-Modified", "not a date")).await;
    let e = client(&bad_len).stat_object(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap_err();
    let er = to_error_response(&e);
    assert_eq!(er.code, "InternalError");
    assert!(er.message.contains("Last-Modified time format is invalid"), "{}", er.message);
    let missing = constant(Resp::new(404)).await;
    let e = client(&missing).stat_object(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap_err();
    let er = to_error_response(&e);
    assert_eq!((er.code.as_str(), er.key.as_str(), er.bucket_name.as_str(), er.status_code), ("NoSuchKey", "o", "bucket", 404));
    let c = client(&missing);
    assert_eq!(to_error_response(&c.stat_object(&(), "x", "o", GetObjectOptions::default()).await.unwrap_err()).code, "InvalidBucketName");
    assert_eq!(to_error_response(&c.stat_object(&(), "bucket", "", GetObjectOptions::default()).await.unwrap_err()).code, "NoSuchKey");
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
    let (i, e) = c.stat_object_partial(&(), "bucket", "o", GetObjectOptions::default()).await;
    assert!(e.is_none());
    assert_eq!((i.e_tag.as_str(), i.size), ("e", 3));
    let (i, e) = c.stat_object_partial(&(), "bucket", "o", GetObjectOptions { version_id: "dm".into(), ..Default::default() }).await;
    assert_eq!(to_error_response(&e.unwrap()).code, "MethodNotAllowed");
    assert!(i.is_delete_marker);
    assert_eq!(i.version_id, "dm");
    let (i, e) = c.stat_object_partial(&(), "bucket", "o", GetObjectOptions { version_id: "gone".into(), ..Default::default() }).await;
    assert_eq!(to_error_response(&e.unwrap()).code, "NoSuchKey");
    assert!(i.replication_ready);
    let (_, e) = c.stat_object_partial(&(), "bucket", "o", GetObjectOptions { version_id: "bad".into(), ..Default::default() }).await;
    assert!(e.is_some());
    let (_, e) = c.stat_object_partial(&(), "x", "o", GetObjectOptions::default()).await;
    assert!(e.is_some());
    let (_, e) = c.stat_object_partial(&(), "bucket", "", GetObjectOptions::default()).await;
    assert!(e.is_some());
    // a transport failure
    let down = Fake::start(|_| Resp::hang_up()).await;
    let (_, e) = client(&down).stat_object_partial(&(), "bucket", "o", GetObjectOptions::default()).await;
    assert!(e.is_some());
}

#[tokio::test]
async fn reading_an_object_streams_the_whole_body() {
    let s3 = MemS3::start().await;
    let data = sample(300_000);
    s3.put("bucket/big.bin", &data);
    let c = client(&s3.fake);
    let mut object = c.get_object(&(), "bucket", "big.bin", GetObjectOptions::default()).await.unwrap();
    assert_eq!(s3.fake.count(), 0, "GetObject is lazy");
    let mut got = Vec::new();
    object.read_to_end(&mut got).await.unwrap();
    assert_eq!(got, data);
    let stat = object.fetch_stat().await.unwrap();
    assert_eq!(stat.size, 300_000);
    assert_eq!(s3.fake.requests().iter().filter(|r| r.method == "GET").count(), 1, "one GET serves the whole read");
    // reading again at EOF yields nothing
    let mut buffer = [0u8; 8];
    assert_eq!(object.read_into(&mut buffer).await.unwrap(), 0);
    object.close().unwrap();
    assert!(object.close().is_err());
    assert!(object.read_into(&mut buffer).await.is_err());
    assert!(object.fetch_stat().await.is_err());
    assert!(object.read_at_offset(&mut buffer, 0).await.is_err());
    assert!(object.seek(0, 0).await.is_err());
    assert_eq!(format!("{object:?}"), "Object{..}");
}

#[tokio::test]
async fn seek_and_read_at_use_range_requests() {
    let s3 = MemS3::start().await;
    let data = sample(1000);
    s3.put("bucket/o", &data);
    let c = client(&s3.fake);
    let mut object = c.get_object(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap();
    // whence 2 needs the size: one HEAD
    assert_eq!(object.seek(-100, 2).await.unwrap(), 900);
    assert_eq!(s3.fake.last().method, "HEAD");
    let mut tail = Vec::new();
    object.read_to_end(&mut tail).await.unwrap();
    assert_eq!(tail, &data[900..]);
    assert_eq!(s3.fake.last().header("range"), Some("bytes=900-"));
    // relative and absolute seeks
    assert_eq!(object.seek(10, 0).await.unwrap(), 10);
    assert_eq!(object.seek(5, 1).await.unwrap(), 15);
    assert_eq!(object.seek(15, 0).await.unwrap(), 15, "seeking to the current offset keeps the stream");
    let mut four = [0u8; 4];
    assert_eq!(object.read_into(&mut four).await.unwrap(), 4);
    assert_eq!(&four, &data[15..19]);
    // errors
    assert!(object.seek(-1, 0).await.unwrap_err().to_string().contains("negative offset"));
    assert!(object.seek(5000, 0).await.unwrap_err().to_string().contains("beyond the end"));
    assert!(object.seek(0, 9).await.unwrap_err().to_string().contains("invalid whence"));
    // positional reads do not move the cursor
    let mut mid = [0u8; 10];
    assert_eq!(object.read_at_offset(&mut mid, 100).await.unwrap(), 10);
    assert_eq!(&mid, &data[100..110]);
    assert_eq!(s3.fake.last().header("range"), Some("bytes=100-109"));
    assert_eq!(object.read_at_offset(&mut [], 0).await.unwrap(), 0);
    assert!(object.read_at_offset(&mut mid, -1).await.is_err());
    assert_eq!(object.read_at_offset(&mut mid, 995).await.unwrap(), 5, "short read at the end");
    assert_eq!(object.read_at_offset(&mut mid, 5000).await.unwrap(), 0, "InvalidRange reads as EOF");
}

#[tokio::test]
async fn lazy_read_errors_surface_as_io_errors() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let mut object = c.get_object(&(), "bucket", "missing", GetObjectOptions::default()).await.unwrap();
    let mut buffer = [0u8; 4];
    let e = object.read_into(&mut buffer).await.unwrap_err();
    assert!(e.to_string().contains("The specified key does not exist"), "{}", e);
    assert!(object.fetch_stat().await.is_err());
    assert!(c.get_object(&(), "x", "o", GetObjectOptions::default()).await.is_err());
    assert!(c.get_object(&(), "bucket", "", GetObjectOptions::default()).await.is_err());
    // an object returned by the low level client cannot seek and has no positional read
    let core = s3lite_s3client::new_core(&s3.fake.host(), s3lite_s3client::Options::<()> { creds: s3lite_s3client::credentials::new_static_v4(AK, SK, ""), region: "us-east-1".into(), ..Default::default() }).unwrap();
    s3.put("bucket/o", b"hello world");
    let (mut body, info, headers) = core.get_object(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap();
    assert_eq!(info.size, 11);
    assert!(!headers.get_value("Etag").is_empty());
    assert_eq!(body.fetch_stat().await.unwrap().size, 11);
    assert!(body.seek(3, 0).await.unwrap_err().to_string().contains("not seekable"));
    assert_eq!(body.seek(0, 0).await.unwrap(), 0);
    assert!(body.read_at_offset(&mut buffer, 0).await.is_err());
    let mut all = String::new();
    body.read_to_string(&mut all).await.unwrap();
    assert_eq!(all, "hello world");
    assert!(core.get_object(&(), "bucket", "nothing", GetObjectOptions::default()).await.is_err());
    assert!(core.get_object(&(), "x", "o", GetObjectOptions::default()).await.is_err());
    assert!(core.get_object(&(), "bucket", "", GetObjectOptions::default()).await.is_err());
}

#[test]
fn blocking_reads_need_a_multi_thread_runtime() {
    let fake_rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let s3 = fake_rt.block_on(MemS3::start());
    s3.put("bucket/o", b"blocking");
    let c = client(&s3.fake);
    // no runtime at all
    let mut object = fake_rt.block_on(c.get_object(&(), "bucket", "o", GetObjectOptions::default())).unwrap();
    let mut buffer = [0u8; 16];
    let e = std::io::Read::read(&mut object, &mut buffer).unwrap_err();
    assert!(e.to_string().contains("needs a tokio runtime"), "{}", e);
    // current-thread runtime
    let ct = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let e = ct.block_on(async { std::io::Read::read(&mut object, &mut buffer).unwrap_err() });
    assert!(e.to_string().contains("multi-thread runtime"), "{}", e);
    // multi-thread runtime
    let n = fake_rt.block_on(async { std::io::Read::read(&mut object, &mut buffer).unwrap() });
    assert_eq!(&buffer[..n], b"blocking");
}

#[tokio::test]
async fn copy_object_server_side() {
    let s3 = MemS3::start().await;
    s3.put("src/a b.txt", b"payload");
    let c = core(&s3.fake);
    let mut metadata = std::collections::HashMap::new();
    metadata.insert("x-amz-metadata-directive".to_string(), "REPLACE".to_string());
    let mut destination = PutObjectOptions::default();
    destination.user_tags.insert("t".into(), "1".into());
    destination.server_side_encryption = Some(encrypt::new_sse());
    destination.internal.source_e_tag = "src-etag".into();
    destination.internal.replication_request = true;
    destination.internal.replication_validity_check = true;
    destination.internal.replication_status = s3lite_s3client::REPLICATION_STATUS_REPLICA;
    let t = Timestamp(chrono::DateTime::parse_from_rfc3339("2024-01-02T03:04:05Z").unwrap().with_timezone(&chrono::Utc));
    destination.internal.source_m_time = t;
    destination.internal.legalhold_timestamp = t;
    destination.internal.retention_timestamp = t;
    destination.internal.tagging_timestamp = t;
    destination.internal.source_version_id = "sv".into();
    let source = CopySrcOptions {
        version_id: "sv".into(),
        match_e_tag: "m".into(),
        no_match_e_tag: "n".into(),
        match_modified_since: Some(t),
        match_unmodified_since: Some(t),
        match_range: true,
        start: 1,
        end: 3,
        encryption: Some(encrypt::sse_copy(encrypt::new_ssec(&[4u8; 32]).unwrap())),
        ..Default::default()
    };
    let info = c.copy_object(&(), ObjectRef::new("src", "a b.txt"), ObjectRef::new("dst", "copy.txt"), CopyObjectOptions { metadata: metadata, source: source, destination: destination }).await.unwrap();
    assert_eq!(info.key, "copy.txt");
    assert_eq!(info.e_tag, crate::memstore::md5_hex(b"payload"));
    assert_eq!(info.version_id, "v-copy");
    assert_eq!(info.last_modified.timestamp(), 1704164645);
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
    assert!(c.copy_object(&(), ObjectRef::new("x", "o"), ObjectRef::new("dst", "o"), CopyObjectOptions { metadata: none(), source: CopySrcOptions::default(), destination: PutObjectOptions::default() }).await.is_err());
    assert!(c.copy_object(&(), ObjectRef::new("src", ""), ObjectRef::new("dst", "o"), CopyObjectOptions { metadata: none(), source: CopySrcOptions::default(), destination: PutObjectOptions::default() }).await.is_err());
    assert!(c.copy_object(&(), ObjectRef::new("src", "o"), ObjectRef::new("x", "o"), CopyObjectOptions { metadata: none(), source: CopySrcOptions::default(), destination: PutObjectOptions::default() }).await.is_err());
    assert!(c.copy_object(&(), ObjectRef::new("src", "o"), ObjectRef::new("dst", ""), CopyObjectOptions { metadata: none(), source: CopySrcOptions::default(), destination: PutObjectOptions::default() }).await.is_err());
    let e = c.copy_object(&(), ObjectRef::new("src", "missing"), ObjectRef::new("dst", "o"), CopyObjectOptions { metadata: none(), source: CopySrcOptions::default(), destination: PutObjectOptions::default() }).await.unwrap_err();
    assert_eq!(to_error_response(&e).code, "NoSuchKey");
}

#[tokio::test]
async fn copy_reports_errors_delivered_in_a_200_response() {
    let fake = constant(Resp::xml(200, "<Error><Code>InternalError</Code><Message>mid copy failure</Message></Error>")).await;
    let c = core(&fake);
    let e = c.copy_object(&(), ObjectRef::new("src", "o"), ObjectRef::new("dst", "o"), CopyObjectOptions { metadata: Default::default(), source: CopySrcOptions::default(), destination: PutObjectOptions::default() }).await.unwrap_err();
    let er = to_error_response(&e);
    assert_eq!((er.code.as_str(), er.message.as_str(), er.status_code, er.key.as_str()), ("InternalError", "mid copy failure", 200, "o"));
    let e = c.copy_object_part(&(), CopyPartArgs { src: ObjectRef::new("src", "o"), dest: ObjectRef::new("dst", "o"), upload_id: "up", part_id: 1, start_offset: 0, length: 10, metadata: Default::default() }).await.unwrap_err();
    assert_eq!(to_error_response(&e).message, "mid copy failure");
}

#[tokio::test]
async fn copy_object_part_builds_the_range_and_parses_checksums() {
    let fake = constant(Resp::xml(200, "<CopyPartResult><ETag>&quot;pe&quot;</ETag><ChecksumCRC32>a</ChecksumCRC32><ChecksumCRC32C>b</ChecksumCRC32C><ChecksumSHA1>c</ChecksumSHA1><ChecksumSHA256>d</ChecksumSHA256><ChecksumCRC64NVME>e</ChecksumCRC64NVME></CopyPartResult>")).await;
    let c = core(&fake);
    let mut meta = std::collections::HashMap::new();
    meta.insert("x-extra".to_string(), "1".to_string());
    let p = c.copy_object_part(&(), CopyPartArgs { src: ObjectRef::new("src", "o"), dest: ObjectRef::new("dst", "o2"), upload_id: "up1", part_id: 2, start_offset: 10, length: 5, metadata: meta }).await.unwrap();
    assert_eq!((p.part_number, p.e_tag.as_str(), p.checksum_crc32.as_str(), p.checksum_crc32_c.as_str(), p.checksum_sha1.as_str(), p.checksum_sha256.as_str(), p.checksum_crc64_nvme.as_str()), (2, "pe", "a", "b", "c", "d", "e"));
    let r = fake.last();
    assert_eq!((r.q("partNumber"), r.q("uploadId")), (Some("2"), Some("up1")));
    assert_eq!(r.header("x-amz-copy-source"), Some("src/o"));
    assert_eq!(r.header("x-amz-copy-source-range"), Some("bytes=10-14"));
    assert_eq!(r.header("x-extra"), Some("1"));
    // a negative length copies the whole source
    c.copy_object_part(&(), CopyPartArgs { src: ObjectRef::new("src", "o"), dest: ObjectRef::new("dst", "o2"), upload_id: "up1", part_id: 1, start_offset: 0, length: -1, metadata: Default::default() }).await.unwrap();
    assert!(fake.last().header("x-amz-copy-source-range").is_none());
    assert!(c.copy_object_part(&(), CopyPartArgs { src: ObjectRef::new("src", "o"), dest: ObjectRef::new("dst", "o2"), upload_id: "up1", part_id: 0, start_offset: 0, length: 1, metadata: Default::default() }).await.unwrap_err().to_string().contains("Part number"));
    assert!(c.copy_object_part(&(), CopyPartArgs { src: ObjectRef::new("src", "o"), dest: ObjectRef::new("dst", "o2"), upload_id: "", part_id: 1, start_offset: 0, length: 1, metadata: Default::default() }).await.unwrap_err().to_string().contains("UploadID"));
    assert!(c.copy_object_part(&(), CopyPartArgs { src: ObjectRef::new("src", "o"), dest: ObjectRef::new("dst", "o2"), upload_id: "u", part_id: 1, start_offset: -1, length: 1, metadata: Default::default() }).await.unwrap_err().to_string().contains("startOffset"));
    for (sb, so, db, dob) in [("x", "o", "dst", "o"), ("src", "", "dst", "o"), ("src", "o", "x", "o"), ("src", "o", "dst", "")] {
        assert!(c.copy_object_part(&(), CopyPartArgs { src: ObjectRef::new(sb, so), dest: ObjectRef::new(db, dob), upload_id: "u", part_id: 1, start_offset: 0, length: 1, metadata: Default::default() }).await.is_err());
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
    let t = c.get_object_tagging(&(), "bucket", "o", s3lite_s3client::GetObjectTaggingOptions { version_id: "v".into(), internal: s3lite_s3client::AdvancedObjectTaggingOptions { replication_proxy_request: "yes".into() } }).await.unwrap();
    assert_eq!(t.to_map().get("k").map(String::as_str), Some("v"));
    let r = fake.last();
    assert_eq!((r.q("tagging"), r.q("versionId"), r.header("x-minio-source-proxy-request")), (Some(""), Some("v"), Some("yes")));
    let new = tags::map_to_object_tags(&[("a".to_string(), "b".to_string())].into()).unwrap();
    c.put_object_tagging(&(), ObjectRef::new("bucket", "o"), &new, s3lite_s3client::PutObjectTaggingOptions { version_id: "v2".into(), internal: s3lite_s3client::AdvancedObjectTaggingOptions { replication_proxy_request: "p".into() } }).await.unwrap();
    let r = fake.last();
    assert_eq!((r.method.as_str(), r.q("versionId"), r.header("x-minio-source-proxy-request")), ("PUT", Some("v2"), Some("p")));
    assert!(r.body_str().contains("<Key>a</Key><Value>b</Value>"));
    c.remove_object_tagging(&(), "bucket", "o", s3lite_s3client::RemoveObjectTaggingOptions { version_id: "v3".into(), internal: s3lite_s3client::AdvancedObjectTaggingOptions { replication_proxy_request: "q".into() } }).await.unwrap();
    let r = fake.last();
    assert_eq!((r.method.as_str(), r.q("versionId"), r.header("x-minio-source-proxy-request")), ("DELETE", Some("v3"), Some("q")));
    // defaults carry no version or proxy header
    c.get_object_tagging(&(), "bucket", "o", Default::default()).await.unwrap();
    assert!(fake.last().header("x-minio-source-proxy-request").is_none());
    c.put_object_tagging(&(), ObjectRef::new("bucket", "o"), &new, Default::default()).await.unwrap();
    c.remove_object_tagging(&(), "bucket", "o", Default::default()).await.unwrap();
    assert!(!fake.last().has_query("versionId"));
    for bad in [("x", "o"), ("bucket", "")] {
        assert!(c.get_object_tagging(&(), bad.0, bad.1, Default::default()).await.is_err());
        assert!(c.put_object_tagging(&(), ObjectRef::new(bad.0, bad.1), &new, Default::default()).await.is_err());
        assert!(c.remove_object_tagging(&(), bad.0, bad.1, Default::default()).await.is_err());
    }
    let invalid = constant(Resp::ok().body(b"<Tagging><TagSet><Tag><Key>#</Key><Value>v</Value></Tag></TagSet></Tagging>")).await;
    assert!(client(&invalid).get_object_tagging(&(), "bucket", "o", Default::default()).await.is_err());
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
    let (mode, until) = c.get_object_retention(&(), "bucket", "o", "ver").await.unwrap();
    assert_eq!(mode, Some(RetentionMode::from("COMPLIANCE")));
    assert_eq!(until.unwrap().timestamp(), chrono::DateTime::parse_from_rfc3339("2030-05-06T07:08:09Z").unwrap().timestamp());
    assert_eq!(fake.last().q("versionId"), Some("ver"));
    let until = Timestamp(chrono::DateTime::parse_from_rfc3339("2030-05-06T07:08:09Z").unwrap().with_timezone(&chrono::Utc));
    c.put_object_retention(&(), "bucket", "o", ObjectRetention { version_id: "ver", mode: Some("GOVERNANCE".into()), retain_until: Some(until), governance_bypass: true }).await.unwrap();
    let r = fake.last();
    assert!(r.body_str().contains("<Mode>GOVERNANCE</Mode><RetainUntilDate>2030-05-06T07:08:09Z</RetainUntilDate>"), "{}", r.body_str());
    assert_eq!((r.q("versionId"), r.header("x-amz-bypass-governance-retention")), (Some("ver"), Some("true")));
    c.put_object_retention(&(), "bucket", "o", ObjectRetention { version_id: "", mode: None, retain_until: None, governance_bypass: false }).await.unwrap();
    assert!(!fake.last().body_str().contains("<Mode>"));
    assert!(!fake.last().has_query("versionId"));
    let state = c.get_object_legal_hold(&(), "bucket", "o", "ver").await.unwrap();
    assert_eq!(state, Some(LegalHoldStatus::from("ON")));
    c.put_object_legal_hold(&(), ObjectRef::new("bucket", "o"), "ver", &"OFF".into()).await.unwrap();
    assert!(fake.last().body_str().contains("<Status>OFF</Status>"));
    c.put_object_legal_hold(&(), ObjectRef::new("bucket", "o"), "", &"ON".into()).await.unwrap();
    assert!(!fake.last().has_query("versionId"));
    assert_eq!(c.get_object_legal_hold(&(), "bucket", "o", "").await.unwrap().is_some(), true);
    let empty = constant(Resp::xml(200, "<Retention/>")).await;
    let (m, t) = client(&empty).get_object_retention(&(), "bucket", "o", "").await.unwrap();
    assert!(m.is_none() && t.is_none());
    let nohold = constant(Resp::xml(200, "<LegalHold/>")).await;
    assert_eq!(client(&nohold).get_object_legal_hold(&(), "bucket", "o", "").await.unwrap(), None);
    for bad in [("x", "o"), ("bucket", "")] {
        assert!(c.get_object_retention(&(), bad.0, bad.1, "").await.is_err());
        assert!(c.put_object_retention(&(), bad.0, bad.1, ObjectRetention { version_id: "", mode: None, retain_until: None, governance_bypass: false }).await.is_err());
        assert!(c.get_object_legal_hold(&(), bad.0, bad.1, "").await.is_err());
        assert!(c.put_object_legal_hold(&(), ObjectRef::new(bad.0, bad.1), "", &"ON".into()).await.is_err());
    }
    assert!(RetentionMode::from("GOVERNANCE").is_valid() && !RetentionMode::from("x").is_valid());
    assert_eq!(RetentionMode::from("COMPLIANCE").string(), "COMPLIANCE");
    assert!(LegalHoldStatus::from("OFF").is_valid() && !LegalHoldStatus::from("x").is_valid());
    assert_eq!(LegalHoldStatus::from(&"ON".to_string()).string(), "ON");
    assert_eq!(&*s3lite_s3client::GOVERNANCE, &RetentionMode::from("GOVERNANCE"));
    assert_eq!(&*s3lite_s3client::COMPLIANCE, &RetentionMode::from("COMPLIANCE"));
}

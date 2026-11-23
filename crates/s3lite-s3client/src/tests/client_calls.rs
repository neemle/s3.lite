//! The client calls the other test files do not reach: bucket listings and settings, retention, removal, the low level
//! multipart, copy and listing primitives, uploads of unknown size, version listings.
use crate::tests::common::{client, constant, core, rd};
use super::fake::{Fake, Resp};
use super::memstore::MemS3;
use crate::{
    to_error_response, AdvancedRemoveOptions, CompletePart, CopyObjectOptions, CopySrcOptions, GetObjectOptions, ListObjectsOptions, ListV2Args, ObjectRef, ObjectUpload, PartUpload, PutObjectOptions, PutObjectPartOptions, RemoveObjectOptions,
    ReplicationStatus, UploadRef,
};
use s3lite_time::Timestamp;
use tokio::sync::mpsc;

async fn collect(mut receiver: mpsc::Receiver<crate::ObjectInfo>) -> Vec<crate::ObjectInfo> {
    let mut out = Vec::new();
    while let Some(item) = receiver.recv().await {
        out.push(item);
    }
    out
}

#[tokio::test]
async fn list_buckets_reads_names_and_creation_dates() {
    let fake = constant(Resp::xml(
        200,
        "<ListAllMyBucketsResult><Buckets><Bucket><Name>a</Name><CreationDate>2024-01-02T03:04:05.000Z</CreationDate></Bucket><Bucket><Name>b</Name></Bucket></Buckets></ListAllMyBucketsResult>",
    ))
    .await;
    let buckets = client(&fake).list_buckets(&()).await.unwrap();
    assert_eq!(buckets.iter().map(|bucket| bucket.name.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    assert_eq!(buckets[0].creation_date, super::utc("2024-01-02T03:04:05Z"));
    assert!(buckets[1].creation_date.is_zero(), "a missing date is the zero time");
    let empty = constant(Resp::xml(200, "<ListAllMyBucketsResult><Owner/></ListAllMyBucketsResult>")).await;
    assert!(client(&empty).list_buckets(&()).await.unwrap().is_empty());
    let broken = constant(Resp::ok().body(b"<ListAllMyBucketsResult>")).await;
    assert!(client(&broken).list_buckets(&()).await.is_err());
}

#[tokio::test]
async fn bucket_versioning_reads_status_prefixes_and_an_empty_answer() {
    let full = constant(Resp::xml(
        200,
        "<VersioningConfiguration><Status>Enabled</Status><MfaDelete>Disabled</MfaDelete><ExcludedPrefixes><Prefix>a/</Prefix><Prefix>b/</Prefix></ExcludedPrefixes><ExcludeFolders>true</ExcludeFolders></VersioningConfiguration>",
    ))
    .await;
    let config = client(&full).get_bucket_versioning(&(), "bucket").await.unwrap();
    assert!(config.enabled());
    assert_eq!((config.mfa_delete.as_str(), config.excluded_prefixes.clone(), config.exclude_folders), ("Disabled", vec!["a/".to_string(), "b/".to_string()], true));
    assert!(full.last().has_query("versioning"));
    let empty = constant(Resp::ok()).await;
    let config = client(&empty).get_bucket_versioning(&(), "bucket").await.unwrap();
    assert!(!config.enabled() && config.status.is_empty());
    assert!(client(&empty).get_bucket_versioning(&(), "x").await.is_err());
    let broken = constant(Resp::ok().body(b"<VersioningConfiguration>")).await;
    assert!(client(&broken).get_bucket_versioning(&(), "bucket").await.is_err());
}

#[tokio::test]
async fn object_lock_configuration_reads_the_default_retention() {
    let lock = |rule: &str| format!("<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled>{rule}</ObjectLockConfiguration>");
    let days = constant(Resp::xml(200, &lock("<Rule><DefaultRetention><Mode>GOVERNANCE</Mode><Days>30</Days></DefaultRetention></Rule>"))).await;
    let (enabled, mode, validity, unit) = client(&days).get_object_lock_config(&(), "bucket").await.unwrap();
    assert_eq!((enabled.as_str(), mode.unwrap().0, validity, unit.as_deref()), ("Enabled", "GOVERNANCE".to_string(), Some(30), Some("DAYS")));
    assert!(days.last().has_query("object-lock"));
    let years = constant(Resp::xml(200, &lock("<Rule><DefaultRetention><Mode>COMPLIANCE</Mode><Years>2</Years></DefaultRetention></Rule>"))).await;
    let (_, mode, validity, unit) = client(&years).get_object_lock_config(&(), "bucket").await.unwrap();
    assert_eq!((mode.unwrap().0, validity, unit.as_deref()), ("COMPLIANCE".to_string(), Some(2), Some("YEARS")));
    let no_mode = constant(Resp::xml(200, &lock("<Rule><DefaultRetention><Days>x</Days></DefaultRetention></Rule>"))).await;
    let (_, mode, validity, unit) = client(&no_mode).get_object_lock_config(&(), "bucket").await.unwrap();
    assert_eq!((mode.is_none(), validity, unit.as_deref()), (true, None, Some("DAYS")));
    let neither = constant(Resp::xml(200, &lock("<Rule><DefaultRetention><Mode>GOVERNANCE</Mode></DefaultRetention></Rule>"))).await;
    let (_, mode, validity, unit) = client(&neither).get_object_lock_config(&(), "bucket").await.unwrap();
    assert_eq!((mode.is_some(), validity, unit), (true, None, None));
    let no_rule = constant(Resp::xml(200, &lock(""))).await;
    let (enabled, mode, validity, unit) = client(&no_rule).get_object_lock_config(&(), "bucket").await.unwrap();
    assert_eq!((enabled.as_str(), mode.is_none(), validity, unit), ("Enabled", true, None, None));
    assert!(client(&no_rule).get_object_lock_config(&(), "x").await.is_err());
    let broken = constant(Resp::ok().body(b"<ObjectLockConfiguration>")).await;
    assert!(client(&broken).get_object_lock_config(&(), "bucket").await.is_err());
}

#[tokio::test]
async fn object_retention_reads_mode_and_date() {
    let fake = constant(Resp::xml(200, "<Retention><Mode>GOVERNANCE</Mode><RetainUntilDate>2030-01-02T03:04:05.000Z</RetainUntilDate></Retention>")).await;
    let c = client(&fake);
    let (mode, until) = c.get_object_retention(&(), "bucket", "o", "").await.unwrap();
    assert_eq!(mode.unwrap().0, "GOVERNANCE");
    assert_eq!(until.unwrap(), super::utc("2030-01-02T03:04:05Z"));
    let request = fake.last();
    assert!(request.has_query("retention") && !request.has_query("versionId"));
    c.get_object_retention(&(), "bucket", "o", "v1").await.unwrap();
    assert_eq!(fake.last().query_value("versionId"), Some("v1"));
    let none = constant(Resp::xml(200, "<Retention/>")).await;
    let (mode, until) = client(&none).get_object_retention(&(), "bucket", "o", "").await.unwrap();
    assert!(mode.is_none() && until.is_none());
    assert!(c.get_object_retention(&(), "x", "o", "").await.is_err());
    assert!(c.get_object_retention(&(), "bucket", "", "").await.is_err());
    let broken = constant(Resp::ok().body(b"<Retention>")).await;
    assert!(client(&broken).get_object_retention(&(), "bucket", "o", "").await.is_err());
}

#[tokio::test]
async fn remove_object_sends_the_replication_headers_of_its_options() {
    let fake = constant(Resp::new(204)).await;
    let c = client(&fake);
    c.remove_object(&(), "bucket", "o", RemoveObjectOptions::default()).await.unwrap();
    let plain = fake.last();
    assert_eq!(plain.method, "DELETE");
    assert!(!plain.has_query("versionId") && plain.headers.iter().all(|(name, _)| !name.starts_with("x-minio-")));
    let options = RemoveObjectOptions {
        force_delete: true,
        version_id: "v1".into(),
        internal: AdvancedRemoveOptions {
            replication_delete_marker: true,
            replication_status: ReplicationStatus("REPLICA".into()),
            replication_m_time: super::utc("2024-01-02T03:04:05Z"),
            replication_request: true,
            replication_validity_check: true,
        },
    };
    c.remove_object(&(), "bucket", "o", options).await.unwrap();
    let request = fake.last();
    assert_eq!(request.query_value("versionId"), Some("v1"));
    for (name, value) in [
        ("x-minio-force-delete", "true"),
        ("x-minio-source-deletemarker", "true"),
        ("x-minio-source-mtime", "2024-01-02T03:04:05Z"),
        ("x-amz-replication-status", "REPLICA"),
        ("x-minio-source-replication-request", "true"),
        ("x-minio-source-replication-check", "true"),
    ] {
        assert_eq!(request.header(name), Some(value), "{name}");
    }
    assert!(c.remove_object(&(), "x", "o", Default::default()).await.is_err());
    assert!(c.remove_object(&(), "bucket", "", Default::default()).await.is_err());
    let denied = constant(Resp::error(403, "AccessDenied", "no")).await;
    assert_eq!(to_error_response(&client(&denied).remove_object(&(), "bucket", "o", Default::default()).await.unwrap_err()).code, "AccessDenied");
}

#[tokio::test]
async fn the_low_level_client_copies_lists_and_reads_through_the_store() {
    let s3 = MemS3::start().await;
    s3.put("bucket/src.txt", b"copy me");
    s3.put("bucket/dir/a", b"a");
    s3.put("bucket/dir/b", b"b");
    let core = core(&s3.fake);
    // copy: source and destination checks, metadata, tags, the replication headers and the version of the source
    let mut destination = PutObjectOptions { user_tags: [("t".to_string(), "1".to_string())].into(), ..Default::default() };
    destination.internal.replication_status = ReplicationStatus("REPLICA".into());
    destination.internal.replication_request = true;
    destination.internal.replication_validity_check = true;
    destination.internal.source_e_tag = "etag".into();
    destination.internal.source_version_id = "dv".into();
    destination.internal.source_m_time = Timestamp::now();
    destination.internal.legalhold_timestamp = Timestamp::now();
    destination.internal.retention_timestamp = Timestamp::now();
    destination.internal.tagging_timestamp = Timestamp::now();
    let options = CopyObjectOptions { metadata: [("x-amz-meta-b".to_string(), "2".to_string()), ("x-amz-meta-a".to_string(), "1".to_string())].into(), source: CopySrcOptions { version_id: "sv".into() }, destination };
    let info = core.copy_object(&(), ObjectRef::new("bucket", "src.txt"), ObjectRef::new("bucket", "dst.txt"), options).await.unwrap();
    assert_eq!((info.key.as_str(), info.version_id.as_str()), ("dst.txt", "v-copy"));
    assert_eq!(s3.get("bucket/dst.txt").unwrap(), b"copy me");
    let request = s3.fake.last();
    assert!(request.header("x-amz-copy-source").unwrap().ends_with("?versionId=sv"));
    assert_eq!(request.query_value("versionId"), Some("dv"));
    assert_eq!((request.header("x-amz-meta-a"), request.header("x-amz-meta-b"), request.header("x-amz-tagging")), (Some("1"), Some("2"), Some("t=1")));
    for name in ["x-amz-replication-status", "x-minio-source-etag", "x-minio-source-replication-request", "x-minio-source-replication-check", "x-minio-source-mtime", "x-minio-source-replication-legalhold-timestamp", "x-minio-source-replication-retention-timestamp", "x-minio-source-replication-tagging-timestamp"] {
        assert!(request.header(name).is_some(), "{name}");
    }
    core.copy_object(&(), ObjectRef::new("bucket", "src.txt"), ObjectRef::new("bucket", "plain.txt"), Default::default()).await.unwrap();
    assert!(!s3.fake.last().header("x-amz-copy-source").unwrap().contains('?'));
    for (source, dest) in [(("x", "o"), ("bucket", "o")), (("bucket", ""), ("bucket", "o")), (("bucket", "o"), ("x", "o")), (("bucket", "o"), ("bucket", ""))] {
        assert!(core.copy_object(&(), ObjectRef::new(source.0, source.1), ObjectRef::new(dest.0, dest.1), Default::default()).await.is_err());
    }
    assert_eq!(to_error_response(&core.copy_object(&(), ObjectRef::new("bucket", "missing"), ObjectRef::new("bucket", "d"), Default::default()).await.unwrap_err()).code, "NoSuchKey");
    let failing = constant(Resp::xml(200, "<Error><Code>InternalError</Code><Message>late failure</Message></Error>")).await;
    let error = super::common::core(&failing).copy_object(&(), ObjectRef::new("bucket", "a"), ObjectRef::new("bucket", "b"), Default::default()).await.unwrap_err();
    assert_eq!((to_error_response(&error).code.as_str(), to_error_response(&error).message.as_str()), ("InternalError", "late failure"));

    // listing pages: ListObjectsV2 with every argument
    let page = core.list_objects_v2("bucket", ListV2Args { prefix: "dir/", delimiter: "/", start_after: "dir/a", continuation_token: "", max_keys: 5 }).await.unwrap();
    assert_eq!(page.contents.iter().map(|object| object.key.as_str()).collect::<Vec<_>>(), ["dir/b"]);
    let request = s3.fake.last();
    assert_eq!((request.query_value("start-after"), request.query_value("max-keys"), request.query_value("delimiter")), (Some("dir/a"), Some("5"), Some("/")));
    let page = core.list_objects_v2("bucket", ListV2Args { continuation_token: "tok", ..Default::default() }).await.unwrap();
    assert!(!page.is_truncated);
    assert_eq!(s3.fake.last().query_value("continuation-token"), Some("tok"));
    assert!(core.list_objects_v2("x", ListV2Args::default()).await.is_err());

    // stat and get through the low level client
    let stat = core.stat_object(&(), "bucket", "src.txt", GetObjectOptions::default()).await.unwrap();
    assert_eq!(stat.size, 7);
    let (mut object, info, headers) = core.get_object(&(), "bucket", "src.txt", GetObjectOptions::default()).await.unwrap();
    assert_eq!(info.size, 7);
    assert!(headers.contains_key("Etag"));
    let mut text = String::new();
    tokio::io::AsyncReadExt::read_to_string(&mut object, &mut text).await.unwrap();
    assert_eq!(text, "copy me");
    assert!(core.get_object(&(), "x", "o", Default::default()).await.is_err());
    assert!(core.get_object(&(), "bucket", "", Default::default()).await.is_err());
}

#[tokio::test]
async fn multipart_primitives_upload_complete_and_abort() {
    let s3 = MemS3::start().await;
    let core = core(&s3.fake);
    let id = core.new_multipart_upload(&(), "bucket", "big", PutObjectOptions { content_type: "text/plain".into(), ..Default::default() }).await.unwrap();
    let up = UploadRef::new("bucket", "big", &id);
    // a part of known size is streamed, one of unknown size is buffered; custom headers and digests travel along
    let mut custom = crate::Header::default();
    custom.add_entry("X-Custom", "v1");
    custom.add_entry("X-Custom", "v2");
    let options = PutObjectPartOptions { md5_base64: "md5".into(), sha256_hex: hex::encode([0u8; 32]), custom_header: custom, disable_content_sha256: false, ..Default::default() };
    let part1 = core.put_object_part(&(), PartUpload::new(up, 1, rd(b"hello ".to_vec()), 6), options).await.unwrap();
    assert_eq!((part1.part_number, part1.size), (1, 6));
    let request = s3.fake.last();
    assert_eq!(request.header("content-md5"), Some("md5"));
    assert!(request.headers.iter().filter(|(name, _)| name == "x-custom").count() >= 1);
    let part2 = core.put_object_part(&(), PartUpload::new(up, 2, rd(b"world".to_vec()), -1), PutObjectPartOptions { disable_content_sha256: true, ..Default::default() }).await.unwrap();
    assert_eq!((part2.part_number, part2.size, part2.e_tag.len()), (2, 5, 32));
    let parts = [part1, part2].into_iter().map(|part| CompletePart { part_number: part.part_number, e_tag: part.e_tag, checksum_crc32: "c".into(), checksum_sha256: "s".into(), ..Default::default() }).collect::<Vec<_>>();
    let info = core.complete_multipart_upload(&(), up, parts, PutObjectOptions::default()).await.unwrap();
    assert_eq!((info.bucket.as_str(), info.key.as_str(), info.version_id.as_str()), ("bucket", "big", "v-complete"));
    assert!(info.e_tag.ends_with("-2"));
    assert_eq!(s3.get("bucket/big").unwrap(), b"hello world");
    let body = s3.fake.last().body_str();
    assert!(body.contains("<PartNumber>1</PartNumber>") && body.contains("<ChecksumCRC32>c</ChecksumCRC32>") && body.contains("<ChecksumSHA256>s</ChecksumSHA256>") && !body.contains("ChecksumSHA1"));

    // invalid arguments
    let up_ref = UploadRef::new("bucket", "big", "id");
    for (bucket, object, id, part) in [("x", "o", "id", 1), ("bucket", "", "id", 1), ("bucket", "o", "id", 0), ("bucket", "o", "", 1)] {
        let target = UploadRef::new(bucket, object, id);
        assert!(core.put_object_part(&(), PartUpload::new(target, part, rd(vec![]), 0), Default::default()).await.is_err(), "{bucket} {object} {id} {part}");
    }
    assert!(core.complete_multipart_upload(&(), UploadRef::new("x", "o", "id"), vec![], Default::default()).await.is_err());
    assert!(core.complete_multipart_upload(&(), UploadRef::new("bucket", "", "id"), vec![], Default::default()).await.is_err());
    assert!(core.new_multipart_upload(&(), "x", "o", Default::default()).await.is_err());
    assert!(core.new_multipart_upload(&(), "bucket", "", Default::default()).await.is_err());
    assert!(core.abort_multipart_upload(&(), "x", "o", "id").await.is_err());
    assert!(core.abort_multipart_upload(&(), "bucket", "", "id").await.is_err());
    assert!(core.abort_multipart_upload(&(), "bucket", "o", "").await.is_err());
    let _ = up_ref;

    let id = core.new_multipart_upload(&(), "bucket", "aborted", Default::default()).await.unwrap();
    core.abort_multipart_upload(&(), "bucket", "aborted", &id).await.unwrap();
    assert_eq!(s3.state.lock().unwrap().aborted, vec![id]);
}

#[tokio::test]
async fn uploads_of_unknown_size_are_multipart_uploads_in_buffered_parts() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let put = |name: &'static str, data: Vec<u8>, options: PutObjectOptions| {
        let c = c.clone();
        async move { c.put_object(&(), ObjectUpload::new("bucket", name, rd(data), -1), options).await }
    };
    // several parts, the last one short
    let info = put("three", b"0123456789ab".to_vec(), PutObjectOptions { part_size: 5, ..Default::default() }).await.unwrap();
    assert_eq!((info.size, s3.get("bucket/three").unwrap()), (12, b"0123456789ab".to_vec()));
    assert!(info.e_tag.ends_with("-3"));
    // an exact multiple of the part size, with digests in every part
    let info = put("exact", b"0123456789".to_vec(), PutObjectOptions { part_size: 5, send_content_md5: true, ..Default::default() }).await.unwrap();
    assert_eq!(info.size, 10);
    assert!(s3.fake.requests().iter().any(|request| request.header("content-md5").is_some()));
    // fewer bytes than one part, and nothing at all
    let info = put("short", b"abc".to_vec(), PutObjectOptions { part_size: 5, disable_content_sha256: true, ..Default::default() }).await.unwrap();
    assert_eq!(info.size, 3);
    let info = put("empty", Vec::new(), PutObjectOptions { part_size: 5, ..Default::default() }).await.unwrap();
    assert_eq!((info.size, s3.get("bucket/empty").unwrap().len()), (0, 0));
    // the default part size
    let info = put("default", b"small".to_vec(), PutObjectOptions::default()).await.unwrap();
    assert_eq!(info.size, 5);
    // a failing upload is aborted
    s3.state.lock().unwrap().fail_part = Some(2);
    let error = put("failing", b"0123456789".to_vec(), PutObjectOptions { part_size: 5, ..Default::default() }).await.unwrap_err();
    assert_eq!(to_error_response(&error).code, "InvalidPart");
    assert_eq!(s3.state.lock().unwrap().aborted.len(), 1);
    assert!(s3.get("bucket/failing").is_none());
}

#[tokio::test]
async fn known_size_uploads_over_the_part_size_are_split_with_and_without_digests() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let data: Vec<u8> = (0..11 * 1024 * 1024u32).map(|i| (i % 251) as u8).collect();
    for (name, md5) in [("streamed", false), ("buffered", true)] {
        let options = PutObjectOptions { part_size: 5 * 1024 * 1024, send_content_md5: md5, ..Default::default() };
        let info = c.put_object(&(), ObjectUpload::new("bucket", name, rd(data.clone()), data.len() as i64), options).await.unwrap();
        assert_eq!(info.size, data.len() as i64);
        assert!(info.e_tag.ends_with("-3"), "{}", info.e_tag);
        assert!(s3.get(&format!("bucket/{name}")).unwrap() == data);
    }
    // the reader ends before the announced size: the digest path reports it, and the upload is aborted
    let error = c.put_object(&(), ObjectUpload::new("bucket", "short", rd(vec![1u8; 100]), 6 * 1024 * 1024), PutObjectOptions { part_size: 5 * 1024 * 1024, send_content_md5: true, ..Default::default() }).await.unwrap_err();
    assert_eq!(to_error_response(&error).code, "UnexpectedEOF");
    assert!(!s3.state.lock().unwrap().aborted.is_empty());
}

#[tokio::test]
async fn small_uploads_that_need_a_digest_are_buffered() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    c.put_object(&(), ObjectUpload::new("bucket", "md5", rd(b"payload".to_vec()), 7), PutObjectOptions { send_content_md5: true, ..Default::default() }).await.unwrap();
    assert!(s3.fake.last().header("content-md5").is_some());
    // a replicated put keeps the version id of the source
    let mut options = PutObjectOptions::default();
    options.internal.source_version_id = "vv".into();
    c.put_object(&(), ObjectUpload::new("bucket", "ver", rd(b"x".to_vec()), 1), options).await.unwrap();
    assert_eq!(s3.fake.last().query_value("versionId"), Some("vv"));
    // the answer carries the modification time and the expiration of the object
    let fake = Fake::start(|_| Resp::ok().header("ETag", "\"e\"").header("Last-Modified", "Tue, 02 Jan 2024 03:04:05 GMT").header("x-amz-expiration", "expiry-date=\"Fri, 21 Dec 2012 00:00:00 GMT\", rule-id=\"r\"")).await;
    let info = client(&fake).put_object(&(), ObjectUpload::new("bucket", "o", rd(b"x".to_vec()), 1), PutObjectOptions::default()).await.unwrap();
    assert_eq!(info.e_tag, "e");
    assert!(!info.last_modified.is_zero() && !info.expiration.is_zero());
}

fn versions_xml(extra: &str, truncated: bool, markers: bool) -> String {
    let next = if markers { "<NextKeyMarker>k%20b</NextKeyMarker><NextVersionIdMarker>v9</NextVersionIdMarker>" } else { "" };
    format!(
        "<ListVersionsResult><Name>b</Name><EncodingType>url</EncodingType><IsTruncated>{truncated}</IsTruncated>{next}\
         <Version><Key>a%20b</Key><VersionId>v1</VersionId><IsLatest>true</IsLatest><ETag>&quot;e1&quot;</ETag><Size>3</Size><LastModified>2024-01-02T03:04:05.000Z</LastModified></Version>\
         <DeleteMarker><Key>gone</Key><VersionId>v2</VersionId><IsLatest>false</IsLatest></DeleteMarker>\
         <CommonPrefixes><Prefix>dir%2F</Prefix></CommonPrefixes><Other/>{extra}</ListVersionsResult>"
    )
}

#[tokio::test]
async fn version_listings_return_versions_delete_markers_and_prefixes() {
    let pages = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = pages.clone();
    let fake = Fake::start(move |request| {
        let page = seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        match page {
            0 => {
                assert!(request.has_query("versions") && request.query_value("key-marker").is_none());
                Resp::xml(200, &versions_xml("", true, true))
            }
            1 => {
                assert_eq!((request.query_value("key-marker"), request.query_value("version-id-marker")), (Some("k b"), Some("v9")));
                Resp::xml(200, &versions_xml("", true, false))
            }
            _ => Resp::xml(200, &versions_xml("", false, false)),
        }
    })
    .await;
    let items = collect(client(&fake).list_objects(&(), "bucket", ListObjectsOptions { with_versions: true, prefix: "p/".into(), recursive: false, with_metadata: false })).await;
    // the second page is truncated without markers: the listing stops there
    assert_eq!(pages.load(std::sync::atomic::Ordering::SeqCst), 2);
    assert_eq!(items.len(), 6);
    assert_eq!((items[0].key.as_str(), items[0].version_id.as_str(), items[0].is_latest, items[0].size), ("a b", "v1", true, 3));
    assert!(items[1].is_delete_marker && items[1].key == "gone");
    assert_eq!(items[2].key, "dir/");
    assert_eq!(fake.requests()[0].query_value("delimiter"), Some("/"));
}

#[tokio::test]
async fn object_listings_carry_user_metadata_tags_prefixes_and_decoded_keys() {
    let body = "<ListBucketResult><Name>b</Name><EncodingType>url</EncodingType><IsTruncated>false</IsTruncated><Prefix>pre%2Ffix</Prefix><Delimiter>%2F</Delimiter><StartAfter>s+a</StartAfter>\
        <Contents><Key>a+b%2Fc</Key><Size>5</Size><ETag>&quot;e&quot;</ETag><UserMetadata><k>v</k></UserMetadata><UserTags>x=1&amp;y=2</UserTags><ChecksumCRC32>c1</ChecksumCRC32><ChecksumCRC32C>c2</ChecksumCRC32C><ChecksumSHA1>c3</ChecksumSHA1><ChecksumSHA256>c4</ChecksumSHA256></Contents>\
        <Contents><Key>plain</Key><Size>x</Size><UserTags>a=1&amp;a=2</UserTags></Contents>\
        <CommonPrefixes><Prefix>d%2F</Prefix></CommonPrefixes></ListBucketResult>";
    let fake = constant(Resp::xml(200, body)).await;
    let items = collect(client(&fake).list_objects(&(), "bucket", ListObjectsOptions { recursive: true, ..Default::default() })).await;
    assert_eq!(items.iter().map(|item| item.key.as_str()).collect::<Vec<_>>(), ["a b/c", "plain", "d/"]);
    assert_eq!(items[0].user_metadata.get("k").map(String::as_str), Some("v"));
    assert_eq!((items[0].user_tags.get("x").map(String::as_str), items[0].user_tags.len()), (Some("1"), 2));
    assert_eq!((items[0].checksum_crc32.as_str(), items[0].checksum_crc32_c.as_str(), items[0].checksum_sha1.as_str(), items[0].checksum_sha256.as_str()), ("c1", "c2", "c3", "c4"));
    assert!(items[1].user_tags.is_empty(), "invalid tags are dropped");
    assert_eq!(items[1].size, 0);
    let core = core(&fake);
    let page = core.list_objects_v2("bucket", ListV2Args::default()).await.unwrap();
    assert_eq!((page.prefix.as_str(), page.delimiter.as_str(), page.start_after.as_str()), ("pre/fix", "/", "s a"));
    assert_eq!(page.common_prefixes[0].prefix, "d/");
    // without url encoding the keys stay as they are
    let plain = constant(Resp::xml(200, "<ListBucketResult><Contents><Key>a%2Bb</Key></Contents><CommonPrefixes><Prefix>p%2F</Prefix></CommonPrefixes></ListBucketResult>")).await;
    let page = super::common::core(&plain).list_objects_v2("bucket", ListV2Args::default()).await.unwrap();
    assert_eq!((page.contents[0].key.as_str(), page.common_prefixes[0].prefix.as_str()), ("a%2Bb", "p%2F"));
}

use crate::tests::common::{client, constant, core, rd};
use crate::tests::fake::{Fake, Resp};
use crate::tests::memstore::MemS3;
use crate::{
    AdvancedRemoveOptions, CompletePart, CopyObjectOptions, CopySrcOptions, GetObjectOptions,
    ListObjectsOptions, ListV2Args, ObjectRef, ObjectUpload, PartUpload, PutObjectOptions,
    PutObjectPartOptions, RemoveObjectOptions, ReplicationStatus, UploadRef, to_error_response,
};
use s3lite_time::Timestamp;
use tokio::sync::mpsc;
use crate::tests::client_calls::reads_object::collect;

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
    let page = super::super::common::core(&plain).list_objects_v2("bucket", ListV2Args::default()).await.unwrap();
    assert_eq!((page.contents[0].key.as_str(), page.common_prefixes[0].prefix.as_str()), ("a%2Bb", "p%2F"));
}

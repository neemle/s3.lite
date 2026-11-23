//! Objects through the object layer of one pool: write, read, range, overwrite, delete, versions, listing, tags.
use super::fixture::TestServer;
use s3lite_crypto::internal::crypto::Type;
use s3lite_ports::cmd::object_api_interface::{DeleteBucketOptions, MakeBucketOptions, ObjectOptions};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::{ListObjectsArgs, ListObjectsV2Args, ListVersionsArgs, ObjectLayer, ObjectRef};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_s3client::pkg::tags;
use s3lite_service_core::cmd::{BucketMetadataRegistry, ObjectDeleter, ObjectIO, buckets};
use s3lite_types::cmd::{HTTPRangeSpec, HTTPRangeSpecMethods, is_err_object_not_found};
use s3lite_types::cmd::bucket_options::BucketOptions;
use s3lite_types::reloc::usage::{ObjectToDelete, ObjectV};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_ctx::Ctx;

fn content(length: usize, seed: u8) -> Vec<u8> {
    (0..length).map(|index| (index as u8).wrapping_mul(31).wrapping_add(seed)).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn objects_of_every_size_round_trip_whole_and_by_range() {
    let server = TestServer::start("round-trip").await;
    server.make_bucket("bucket").await;
    // empty, inline in xl.meta, one block, and several blocks of one MiB
    for (index, size) in [0usize, 12, 4096, 200 * 1024, 3 * 1024 * 1024 + 17].into_iter().enumerate() {
        let name = format!("object-{index}");
        let data = content(size, index as u8);
        let stored = server.put_object("bucket", &name, &data).await;
        assert_eq!(stored.size, size as i64);
        assert_eq!(server.read_object("bucket", &name).await.unwrap(), data, "size {size}");
        let info = server.stat_object("bucket", &name, ObjectOptions::default()).await.unwrap();
        assert_eq!((info.size, info.name.as_str(), info.e_tag.clone()), (size as i64, name.as_str(), stored.e_tag.clone()));
        if size < 100 {
            continue;
        }
        let ranges = [(0, 3), (size as i64 / 2, size as i64 / 2 + 99), ((1 << 20) - 5, (1 << 20) + 5), (size as i64 - 10, size as i64 - 1)];
        for (start, end) in ranges {
            if end >= size as i64 {
                continue;
            }
            let range = HTTPRangeSpec { is_suffix_length: false, start, end };
            let part = server.read_object_with("bucket", &name, Some(range), ObjectOptions::default()).await.unwrap();
            assert_eq!(part, data[start as usize..=end as usize], "size {size} range {start}-{end}");
        }
        let suffix = HTTPRangeSpec { is_suffix_length: true, start: -7, end: -1 };
        let tail = server.read_object_with("bucket", &name, Some(suffix), ObjectOptions::default()).await.unwrap();
        assert_eq!(tail, data[size - 7..]);
    }
    let beyond = HTTPRangeSpec { is_suffix_length: false, start: 1 << 40, end: (1 << 40) + 5 };
    assert!(server.read_object_with("bucket", "object-1", Some(beyond), ObjectOptions::default()).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_object_is_replaced_by_a_new_write_and_gone_after_its_delete() {
    let server = TestServer::start("replace").await;
    server.make_bucket("bucket").await;
    server.put_object("bucket", "key", b"first").await;
    server.put_object("bucket", "key", &content(300_000, 3)).await;
    assert_eq!(server.read_object("bucket", "key").await.unwrap(), content(300_000, 3));

    server.delete_object("bucket", "key", ObjectOptions::default()).await.unwrap();
    let error = server.read_object("bucket", "key").await.unwrap_err();
    assert!(is_err_object_not_found(&error), "{error}");
    let error = server.stat_object("bucket", "key", ObjectOptions::default()).await.unwrap_err();
    assert!(is_err_object_not_found(&error), "{error}");
    let error = server.stat_object("no-such-bucket", "key", ObjectOptions::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, BucketNotFound>(&error).is_some(), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_versions_of_an_object_are_kept_and_a_delete_leaves_a_marker() {
    let server = TestServer::start("versions").await;
    let ctx = Ctx::background();
    server.objects().make_bucket(&ctx, "bucket", MakeBucketOptions { versioning_enabled: true, ..Default::default() }).await.unwrap();
    let versioned = || ObjectOptions { versioned: true, ..Default::default() };

    let first = server.put_object_with("bucket", "key", b"one", versioned()).await;
    let second = server.put_object_with("bucket", "key", b"two", versioned()).await;
    assert!(!first.version_id.is_empty() && first.version_id != second.version_id);
    assert_eq!(server.read_object("bucket", "key").await.unwrap(), b"two");
    let older = ObjectOptions { version_id: first.version_id.clone(), versioned: true, ..Default::default() };
    assert_eq!(server.read_object_with("bucket", "key", None, older.clone()).await.unwrap(), b"one");

    let marker = server.delete_object("bucket", "key", versioned()).await.unwrap();
    assert!(marker.delete_marker);
    assert!(server.read_object("bucket", "key").await.is_err(), "the marker hides the object");
    let marked = server.stat_object("bucket", "key", ObjectOptions { version_id: marker.version_id.clone(), versioned: true, ..Default::default() }).await;
    assert!(marked.is_err(), "a delete marker has no content to stat");
    assert_eq!(server.read_object_with("bucket", "key", None, older.clone()).await.unwrap(), b"one", "older versions stay readable");

    let versions = server.objects().list_object_versions(&ctx, ListVersionsArgs { bucket: "bucket", prefix: "", marker: "", version_marker: "", delimiter: "", max_keys: 100 }).await.unwrap();
    let listed: Vec<(&str, bool, bool)> = versions.objects.iter().map(|version| (version.version_id.as_str(), version.delete_marker, version.is_latest)).collect();
    assert_eq!(listed.len(), 3);
    assert!(listed.contains(&(marker.version_id.as_str(), true, true)));

    // removing the marker brings the latest content back
    server.delete_object("bucket", "key", ObjectOptions { version_id: marker.version_id.clone(), versioned: true, ..Default::default() }).await.unwrap();
    assert_eq!(server.read_object("bucket", "key").await.unwrap(), b"two");
    server.delete_object("bucket", "key", ObjectOptions { version_id: second.version_id.clone(), versioned: true, ..Default::default() }).await.unwrap();
    assert_eq!(server.read_object("bucket", "key").await.unwrap(), b"one");
}

#[tokio::test(flavor = "multi_thread")]
async fn listings_page_and_group_by_prefix() {
    let server = TestServer::start("listing").await;
    let ctx = Ctx::background();
    server.make_bucket("bucket").await;
    for name in ["a/1", "a/2", "b/1", "c", "d"] {
        server.put_object("bucket", name, name.as_bytes()).await;
    }
    let objects = server.objects();

    let flat = objects.list_objects(&ctx, ListObjectsArgs { bucket: "bucket", prefix: "", marker: "", delimiter: "", max_keys: 100 }).await.unwrap();
    assert_eq!(flat.objects.iter().map(|object| object.name.as_str()).collect::<Vec<_>>(), vec!["a/1", "a/2", "b/1", "c", "d"]);

    let grouped = objects.list_objects(&ctx, ListObjectsArgs { bucket: "bucket", prefix: "", marker: "", delimiter: "/", max_keys: 100 }).await.unwrap();
    assert_eq!(grouped.prefixes, vec!["a/".to_string(), "b/".to_string()]);
    assert_eq!(grouped.objects.iter().map(|object| object.name.as_str()).collect::<Vec<_>>(), vec!["c", "d"]);

    let first_page = objects.list_objects(&ctx, ListObjectsArgs { bucket: "bucket", prefix: "", marker: "", delimiter: "", max_keys: 2 }).await.unwrap();
    assert!(first_page.is_truncated);
    assert_eq!(first_page.objects.len(), 2);
    let second_page = objects.list_objects(&ctx, ListObjectsArgs { bucket: "bucket", prefix: "", marker: &first_page.next_marker, delimiter: "", max_keys: 100 }).await.unwrap();
    assert_eq!(second_page.objects.iter().map(|object| object.name.as_str()).collect::<Vec<_>>(), vec!["b/1", "c", "d"]);

    let v2 = objects.list_objects_v2(&ctx, ListObjectsV2Args { bucket: "bucket", prefix: "a/", continuation_token: "", delimiter: "", max_keys: 100, fetch_owner: false, start_after: "a/1" }).await.unwrap();
    assert_eq!(v2.objects.iter().map(|object| object.name.as_str()).collect::<Vec<_>>(), vec!["a/2"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_batch_delete_reports_each_object() {
    let server = TestServer::start("batch-delete").await;
    let ctx = Ctx::background();
    server.make_bucket("bucket").await;
    for name in ["one", "two", "three"] {
        server.put_object("bucket", name, name.as_bytes()).await;
    }
    let to_delete: Vec<ObjectToDelete> = ["one", "three", "never-written"].iter().map(|name| ObjectToDelete { object_v: ObjectV { object_name: name.to_string(), ..Default::default() }, ..Default::default() }).collect();
    let (deleted, errors) = server.objects().delete_objects(&ctx, "bucket", to_delete, ObjectOptions::default()).await;
    assert_eq!(deleted.len(), 3);
    assert_eq!(errors.len(), 3);
    assert!(errors[0].is_none() && errors[1].is_none());
    assert!(server.read_object("bucket", "one").await.is_err());
    assert!(server.read_object("bucket", "three").await.is_err());
    assert_eq!(server.read_object("bucket", "two").await.unwrap(), b"two");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tags_of_an_object_are_set_read_and_removed() {
    let server = TestServer::start("tags").await;
    let ctx = Ctx::background();
    server.make_bucket("bucket").await;
    server.put_object("bucket", "key", b"data").await;
    let objects = server.objects();

    assert!(objects.get_object_tags(&ctx, "bucket", "key", ObjectOptions::default()).await.unwrap().is_none_or(|tags| tags.count() == 0));
    let tagged = objects.put_object_tags(&ctx, ObjectRef::new("bucket", "key"), "colour=red&size=big", ObjectOptions::default()).await.unwrap();
    assert!(tagged.user_tags.contains("colour=red"));
    let tags = objects.get_object_tags(&ctx, "bucket", "key", ObjectOptions::default()).await.unwrap().unwrap();
    assert_eq!((tags.count(), tags.string()), (2, tagged.user_tags.clone()));
    objects.delete_object_tags(&ctx, "bucket", "key", ObjectOptions::default()).await.unwrap();
    let cleared = server.stat_object("bucket", "key", ObjectOptions::default()).await.unwrap();
    assert!(cleared.user_tags.is_empty());
    assert_eq!(server.read_object("bucket", "key").await.unwrap(), b"data", "tagging leaves the content alone");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_with_objects_is_not_deleted_unless_forced() {
    let server = TestServer::start("delete-bucket").await;
    let ctx = Ctx::background();
    let objects = server.objects();
    server.make_bucket("bucket").await;
    server.put_object("bucket", "key", b"data").await;

    let error = objects.delete_bucket(&ctx, "bucket", DeleteBucketOptions::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, BucketNotEmpty>(&error).is_some(), "{error}");
    objects.delete_bucket(&ctx, "bucket", DeleteBucketOptions { force: true, ..Default::default() }).await.unwrap();
    assert!(objects.get_bucket_info(&ctx, "bucket", BucketOptions::default()).await.is_err());
    let buckets = objects.list_buckets(&ctx, BucketOptions::default()).await.unwrap();
    assert!(buckets.iter().all(|bucket| bucket.name != "bucket"));
}

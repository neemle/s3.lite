//! Multipart uploads and server side copies through the pool layer.
use super::fixture::{PoolShape, TestServer, put_reader};
use s3lite_pools::{
    ErasureObjectsErasureMultipart1, ErasureObjectsErasureMultipart4,
    ErasureObjectsErasureMultipart5, ErasureObjectsErasureMultipart6,
    ErasureObjectsErasureMultipart8,
};
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::{CopySpec, ListUploadsArgs, ObjectLayer, PartRef, PartsPage, UploadRef};
use s3lite_rpc_client::cmd::peer_rest_client::rest;
use s3lite_service_core::cmd::ObjectIO;
use s3lite_types::cmd::{CompletePart, ObjectInfo};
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

const MIB: usize = 1024 * 1024;

fn data(length: usize, seed: u8) -> Vec<u8> {
    (0..length).map(|index| (index as u8).wrapping_mul(13).wrapping_add(seed)).collect()
}

async fn upload_in_parts(server: &TestServer, bucket: &str, object: &str, parts: &[Vec<u8>]) -> ObjectInfo {
    let ctx = Ctx::background();
    let objects = server.objects();
    let started = objects.new_multipart_upload(&ctx, bucket, object, ObjectOptions::default()).await.unwrap();
    let upload = UploadRef::new(bucket, object, &started.upload_id);
    let mut complete = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let part_id = index as i32 + 1;
        let stored = objects.put_object_part(&ctx, PartRef { upload, part_id }, put_reader(part), ObjectOptions::default()).await.unwrap();
        assert_eq!((stored.part_number, stored.size), (part_id, part.len() as i64));
        complete.push(CompletePart { part_number: part_id, e_tag: stored.e_tag, ..Default::default() });
    }
    objects.complete_multipart_upload(&ctx, upload, complete, ObjectOptions::default()).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn parts_are_listed_and_completed_into_one_object_in_every_layout() {
    for (tag, shapes) in [("mp-one", vec![PoolShape::new(1, 4)]), ("mp-sets", vec![PoolShape::new(2, 4)]), ("mp-pools", vec![PoolShape::new(1, 4), PoolShape::new(1, 4)])] {
        let server = TestServer::start_shaped(tag, &shapes).await;
        let ctx = Ctx::background();
        let objects = server.objects();
        server.make_bucket("bucket").await;

        let started = objects.new_multipart_upload(&ctx, "bucket", "big", ObjectOptions::default()).await.unwrap();
        assert!(!started.upload_id.is_empty());
        let upload = UploadRef::new("bucket", "big", &started.upload_id);
        let uploads = objects.list_multipart_uploads(&ctx, ListUploadsArgs { bucket: "bucket", prefix: "", key_marker: "", upload_id_marker: "", delimiter: "", max_uploads: 10 }).await.unwrap();
        assert_eq!(uploads.uploads.len(), 1, "{tag}");
        assert_eq!(uploads.uploads[0].upload_id, started.upload_id);
        assert_eq!(objects.get_multipart_info(&ctx, upload, ObjectOptions::default()).await.unwrap().object, "big");

        let (first, second, last) = (data(5 * MIB, 1), data(5 * MIB + 3, 2), data(1234, 3));
        let mut complete = Vec::new();
        for (index, part) in [&first, &second, &last].into_iter().enumerate() {
            let part_id = index as i32 + 1;
            let stored = objects.put_object_part(&ctx, PartRef { upload, part_id }, put_reader(part), ObjectOptions::default()).await.unwrap();
            complete.push(CompletePart { part_number: part_id, e_tag: stored.e_tag, ..Default::default() });
        }
        let page = objects.list_object_parts(&ctx, upload, PartsPage { part_number_marker: 0, max_parts: 2 }, ObjectOptions::default()).await.unwrap();
        assert_eq!(page.parts.len(), 2);
        assert!(page.is_truncated);
        let rest = objects.list_object_parts(&ctx, upload, PartsPage { part_number_marker: page.next_part_number_marker, max_parts: 10 }, ObjectOptions::default()).await.unwrap();
        assert_eq!(rest.parts.len(), 1);

        let info = objects.complete_multipart_upload(&ctx, upload, complete, ObjectOptions::default()).await.unwrap();
        assert_eq!(info.size as usize, first.len() + second.len() + last.len());
        assert!(info.e_tag.ends_with("-3\"") || info.e_tag.ends_with("-3"), "{}", info.e_tag);
        let whole = server.read_object("bucket", "big").await.unwrap();
        assert_eq!(&whole[..5 * MIB], &first[..], "{tag}");
        assert_eq!(&whole[5 * MIB..10 * MIB + 3], &second[..]);
        assert_eq!(&whole[10 * MIB + 3..], &last[..]);
        let after = objects.list_multipart_uploads(&ctx, ListUploadsArgs { bucket: "bucket", prefix: "", key_marker: "", upload_id_marker: "", delimiter: "", max_uploads: 10 }).await.unwrap();
        assert!(after.uploads.is_empty(), "a completed upload is gone");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_upload_is_aborted_and_a_wrong_part_list_is_refused() {
    let server = TestServer::start_pools("mp-abort", 2).await;
    let ctx = Ctx::background();
    let objects = server.objects();
    server.make_bucket("bucket").await;

    let started = objects.new_multipart_upload(&ctx, "bucket", "key", ObjectOptions::default()).await.unwrap();
    let upload = UploadRef::new("bucket", "key", &started.upload_id);
    let stored = objects.put_object_part(&ctx, PartRef { upload, part_id: 1 }, put_reader(&data(100, 0)), ObjectOptions::default()).await.unwrap();
    let wrong_tag = vec![CompletePart { part_number: 1, e_tag: "0123456789abcdef0123456789abcdef".to_string(), ..Default::default() }];
    assert!(objects.complete_multipart_upload(&ctx, upload, wrong_tag, ObjectOptions::default()).await.is_err());
    let missing_part = vec![CompletePart { part_number: 2, e_tag: stored.e_tag.clone(), ..Default::default() }];
    assert!(objects.complete_multipart_upload(&ctx, upload, missing_part, ObjectOptions::default()).await.is_err());

    objects.abort_multipart_upload(&ctx, upload, ObjectOptions::default()).await.unwrap();
    assert!(objects.get_multipart_info(&ctx, upload, ObjectOptions::default()).await.is_err());
    assert!(objects.abort_multipart_upload(&ctx, upload, ObjectOptions::default()).await.is_err());
    assert!(objects.put_object_part(&ctx, PartRef { upload, part_id: 2 }, put_reader(b"late"), ObjectOptions::default()).await.is_err());
    assert!(server.read_object("bucket", "key").await.is_err(), "nothing was written");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_metadata_of_an_object_is_copied_over_itself_and_a_replaced_upload_keeps_the_new_content() {
    let server = TestServer::start("copy-metadata").await;
    let ctx = Ctx::background();
    let objects = server.objects();
    server.make_bucket("bucket").await;
    server.put_object("bucket", "key", b"content of the object").await;

    let mut source = server.stat_object("bucket", "key", ObjectOptions::default()).await.unwrap();
    source.user_defined.insert("x-amz-meta-colour".to_string(), "blue".to_string());
    source.metadata_only = true;
    let copied = objects.copy_object(&ctx, CopySpec { src_bucket: "bucket", src_object: "key", dst_bucket: "bucket", dst_object: "key", src_info: source, src_opts: ObjectOptions::default(), dst_opts: ObjectOptions::default() }).await.unwrap();
    assert_eq!(copied.user_defined.get("x-amz-meta-colour").map(String::as_str), Some("blue"));
    let stat = server.stat_object("bucket", "key", ObjectOptions::default()).await.unwrap();
    assert_eq!(stat.user_defined.get("x-amz-meta-colour").map(String::as_str), Some("blue"));
    assert_eq!(server.read_object("bucket", "key").await.unwrap(), b"content of the object");

    let rejected = objects.copy_object(&ctx, CopySpec { src_bucket: "bucket", src_object: "key", dst_bucket: "bucket", dst_object: "other", src_info: stat, src_opts: ObjectOptions::default(), dst_opts: ObjectOptions::default() }).await;
    assert!(rejected.is_err(), "a copy of data between two objects is made by the handler, not by the object layer");

    let replaced = upload_in_parts(&server, "bucket", "key", &[data(2 * MIB, 9)]).await;
    assert_eq!(replaced.size as usize, 2 * MIB);
    assert_eq!(server.read_object("bucket", "key").await.unwrap(), data(2 * MIB, 9));
}

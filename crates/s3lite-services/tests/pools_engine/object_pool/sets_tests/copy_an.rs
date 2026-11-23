use crate::env::*;
use s3lite_services::prelude::*;
use crate::object_pool::fixture::{PoolShape, TestServer, put_reader};
use s3lite_services::admin_types;
use s3lite_ctx::Ctx;
use std::path::PathBuf;
use crate::object_pool::sets_tests::constants::{BUCKET, V1, V2};
use crate::object_pool::sets_tests::format_drive::{names_in_set, sets_of};

// ----------------------------------------------------------------------------- operations over the sets

async fn two_set_pool(tag: &str, versioned: bool) -> (TestServer, Arc<ErasureSets>) {
    let server = TestServer::start_shaped(tag, &[PoolShape::new(2, 4)]).await;
    let options = MakeBucketOptions { versioning_enabled: versioned, ..Default::default() };
    server.objects().make_bucket(&Ctx::background(), BUCKET, options).await.expect("a bucket");
    let sets = sets_of(&server, 0);
    (server, sets)
}

fn versioned(version_id: &str) -> ObjectOptions {
    ObjectOptions { versioned: true, version_id: version_id.to_string(), ..Default::default() }
}

fn named_version_of(version_id: &str) -> ObjectOptions {
    ObjectOptions { version_id: version_id.to_string(), ..Default::default() }
}

async fn read_through_sets(sets: &ErasureSets, object: &str) -> Vec<u8> {
    let request = ReadRequest { rs: None, headers: http::HeaderMap::new() };
    let mut reader = ObjectIO::get_object_n_info(sets, &Ctx::background().to_token(), ObjectRef::new(BUCKET, object), request, ObjectOptions::default()).await.expect("the object");
    let mut content = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut reader.reader, &mut content).await.expect("the content");
    reader.close().expect("the reader is closed");
    content
}

fn copy_spec<'a>(source: &'a str, destination: &'a str, src_info: ObjectInfo, options: (ObjectOptions, ObjectOptions)) -> CopySpec<'a> {
    CopySpec { src_bucket: BUCKET, src_object: source, dst_bucket: BUCKET, dst_object: destination, src_info, src_opts: options.0, dst_opts: options.1 }
}

async fn stored_info(sets: &ErasureSets, object: &str) -> ObjectInfo {
    sets.get_object_info(&Ctx::background(), BUCKET, object, ObjectOptions::default()).await.expect("the object info")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_between_two_sets_writes_the_content_and_the_metadata_of_the_source_into_the_set_of_the_destination() {
    let (server, sets) = two_set_pool("sets-copy-across", false).await;
    let (source, destination) = (names_in_set(&sets, 0, 1).remove(0), names_in_set(&sets, 1, 1).remove(0));
    server.put_object(BUCKET, &source, b"content of the source").await;
    let mut info = stored_info(&sets, &source).await;
    info.metadata_only = true;
    info.user_defined.insert("x-amz-meta-colour".to_string(), "blue".to_string());
    info.put_obj_reader = Some(Arc::new(put_reader(b"content of the source")));

    let copied = sets.copy_object(copy_spec(&source, &destination, info, Default::default())).await.expect("the copy");

    assert_eq!(copied.size, 21);
    assert_eq!(read_through_sets(&sets, &destination).await, b"content of the source");
    assert_eq!(stored_info(&sets, &destination).await.user_defined.get("x-amz-meta-colour").map(String::as_str), Some("blue"));
    assert_eq!(read_through_sets(&sets, &source).await, b"content of the source", "the source stays");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_whose_reader_is_shared_with_another_holder_still_writes_the_content() {
    let (server, sets) = two_set_pool("sets-copy-shared", false).await;
    let (source, destination) = (names_in_set(&sets, 0, 1).remove(0), names_in_set(&sets, 1, 1).remove(0));
    server.put_object(BUCKET, &source, b"shared reader content").await;
    let reader = Arc::new(put_reader(b"shared reader content"));
    let other_holder = reader.clone();
    let mut info = stored_info(&sets, &source).await;
    info.metadata_only = true;
    info.put_obj_reader = Some(reader);

    sets.copy_object(copy_spec(&source, &destination, info, Default::default())).await.expect("the copy");

    assert_eq!(read_through_sets(&sets, &destination).await, b"shared reader content");
    drop(other_holder);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_that_cannot_be_done_in_place_and_has_no_data_to_write_is_an_invalid_argument() {
    let (server, sets) = two_set_pool("sets-copy-no-data", false).await;
    let same_set = names_in_set(&sets, 0, 2);
    let other_set = names_in_set(&sets, 1, 1);
    server.put_object(BUCKET, &same_set[0], b"data").await;
    let stored = stored_info(&sets, &same_set[0]).await;
    let invalid = |error: Error| s3lite_errkit::has(&error, &RequestError::InvalidArgument);

    // another set
    let info = ObjectInfo { metadata_only: true, ..stored.clone() };
    assert!(invalid(sets.copy_object(copy_spec(&same_set[0], &other_set[0], info, Default::default())).await.expect_err("no reader")));
    // the same set, but the copy rewrites the data
    let info = ObjectInfo { metadata_only: false, ..stored.clone() };
    assert!(invalid(sets.copy_object(copy_spec(&same_set[0], &same_set[1], info, Default::default())).await.expect_err("no reader")));
    // the same set, an object that is stored in a legacy layout is not copied in place
    let info = ObjectInfo { metadata_only: true, legacy: true, ..stored.clone() };
    assert!(invalid(sets.copy_object(copy_spec(&same_set[0], &same_set[0], info, Default::default())).await.expect_err("no reader")));
    // a versioned destination of an object that is stored in a legacy layout: not in place
    let info = ObjectInfo { metadata_only: true, legacy: true, ..stored.clone() };
    assert!(invalid(sets.copy_object(copy_spec(&same_set[0], &same_set[0], info, (named_version_of(V1), versioned("")))).await.expect_err("no reader")));
    // a versioned destination from the version it is: there is no new version to make
    let info = ObjectInfo { metadata_only: true, ..stored.clone() };
    assert!(invalid(sets.copy_object(copy_spec(&same_set[0], &same_set[0], info, (ObjectOptions::default(), versioned("")))).await.expect_err("no reader")));
    // the same set into an unversioned destination from a named version of the source: not in place either
    let info = ObjectInfo { metadata_only: true, ..stored };
    assert!(invalid(sets.copy_object(copy_spec(&same_set[0], &same_set[0], info, (named_version_of(V1), ObjectOptions::default()))).await.expect_err("no reader")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_metadata_copy_inside_a_set_changes_the_addressed_version_or_adds_a_version_that_refers_to_the_content() {
    let (_server, sets) = two_set_pool("sets-copy-versions", true).await;
    let name = names_in_set(&sets, 0, 1).remove(0);
    let ctx = Ctx::background();
    sets.put_object(ObjectRef::new(BUCKET, &name), &mut put_reader(b"versioned content"), versioned(V1)).await.expect("a version");
    let source = sets.get_object_info(&ctx, BUCKET, &name, ObjectOptions { version_id: V1.to_string(), ..Default::default() }).await.expect("the version");

    // the version that is named for the source and the destination is changed where it is
    let mut changed = ObjectInfo { metadata_only: true, ..source.clone() };
    changed.user_defined.insert("x-amz-meta-colour".to_string(), "green".to_string());
    sets.copy_object(copy_spec(&name, &name, changed, (versioned(V1), versioned(V1)))).await.expect("the copy in place");
    let after = sets.get_object_info(&ctx, BUCKET, &name, ObjectOptions { version_id: V1.to_string(), ..Default::default() }).await.expect("the version");
    assert_eq!(after.user_defined.get("x-amz-meta-colour").map(String::as_str), Some("green"));

    // into a versioned destination without a version: a new version that refers to the content of the old one
    let referring = ObjectInfo { metadata_only: true, ..after };
    let copied = sets.copy_object(copy_spec(&name, &name, referring, (versioned(V1), ObjectOptions { versioned: true, ..Default::default() }))).await.expect("the copy by reference");
    assert_ne!(copied.version_id, V1);
    assert_eq!(stored_info(&sets, &name).await.version_id, copied.version_id, "the new version is the latest");
    assert_eq!(read_through_sets(&sets, &name).await, b"versioned content");

    // into a versioned destination with a version of its own: the new version has that id
    let named = ObjectInfo { metadata_only: true, ..stored_info(&sets, &name).await };
    let kept = sets.copy_object(copy_spec(&name, &name, named, (versioned(V1), versioned(V2)))).await.expect("the copy by reference to a named version");
    assert_eq!(kept.version_id, V2);
    assert!(sets.get_object_info(&ctx, BUCKET, &name, named_version_of(V2)).await.is_ok());
    assert!(sets.get_object_info(&ctx, BUCKET, &name, named_version_of(V1)).await.is_ok(), "the version it was made from stays");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_uploads_of_an_object_are_listed_and_aborted_by_the_set_of_the_object() {
    let (_server, sets) = two_set_pool("sets-uploads", false).await;
    let ctx = Ctx::background();
    let name = names_in_set(&sets, 1, 1).remove(0);
    let upload = sets.new_multipart_upload(&ctx, BUCKET, &name, ObjectOptions::default()).await.expect("an upload");
    let args = || ListUploadsArgs { bucket: BUCKET, prefix: &name, key_marker: "", upload_id_marker: "", delimiter: "", max_uploads: 100 };

    let listed = sets.list_multipart_uploads(args()).await.expect("the list");
    assert_eq!(listed.uploads.iter().map(|info| info.upload_id.clone()).collect::<Vec<_>>(), vec![upload.upload_id.clone()]);

    sets.abort_multipart_upload(UploadRef::new(BUCKET, &name, &upload.upload_id), ObjectOptions::default()).await.expect("the abort");
    assert!(sets.list_multipart_uploads(args()).await.expect("the list").uploads.is_empty());
    assert!(sets.abort_multipart_upload(UploadRef::new(BUCKET, &name, &upload.upload_id), ObjectOptions::default()).await.is_err(), "an upload that is gone cannot be aborted again");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sets_refuse_to_delete_all_versions_of_an_object_at_once() {
    let (server, sets) = two_set_pool("sets-delete-all", false).await;
    server.put_object(BUCKET, "kept", b"data").await;

    let refused = sets.delete_object(&Ctx::background(), BUCKET, "kept", ObjectOptions { delete_all_versions: true, ..Default::default() }).await;

    assert!(refused.is_err());
    assert_eq!(read_through_sets(&sets, "kept").await, b"data", "nothing was deleted");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_of_an_exact_key_by_the_prefix_delete_is_a_delete_of_one_object() {
    let (server, sets) = two_set_pool("sets-delete-exact", false).await;
    let ctx = Ctx::background();
    let (exact, longer) = ("report".to_string(), "report-2".to_string());
    server.put_object(BUCKET, &exact, b"one").await;
    server.put_object(BUCKET, &longer, b"two").await;

    sets.delete_object(&ctx, BUCKET, &exact, ObjectOptions { delete_prefix: true, delete_prefix_object: true, ..Default::default() }).await.expect("the delete");

    assert!(sets.get_object_info(&ctx, BUCKET, &exact, ObjectOptions::default()).await.is_err(), "the object is gone");
    assert!(sets.get_object_info(&ctx, BUCKET, &longer, ObjectOptions::default()).await.is_ok(), "an object whose name only starts with the key stays");
}

//! The calls on an open multipart upload of a node with more than one pool: the pool that knows the upload answers, a
//! pool that is being decommissioned is not asked, and an upload no pool knows is answered as the invalid upload it is.
use super::multipart_new_tests::decommission;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_errkit::find as find_err;
use s3lite_types::{
    cmd::{CompletePart, InvalidUploadID},
    reloc::api_shapes::MAX_PARTS_LIST,
};
use std::sync::Arc;

const KEY: &str = "archive/big.bin";
const PART: &[u8] = b"the only part of the upload, which is the last one";
const ALL_PARTS: PartsPage = PartsPage { part_number_marker: 0, max_parts: MAX_PARTS_LIST as i32 };
/// A well-formed upload ID of the form the server issues, which no pool was ever asked to start.
const UNKNOWN_UPLOAD: &str = "MGYwZTBkMGMtMGIwYS00OTA4LTg3MDYtMDUwNDAzMDIwMTAweDE3MDAwMDAwMDAwMDAwMDAwMDA";

/// An upload that one pool of the node holds and the pools layer did not place.
async fn start_in(pools: &ErasureServerPools, pool: usize) -> String {
    pools.server_pools[pool].new_multipart_upload(&Ctx::background(), WRITABLE_BUCKET, KEY, Default::default()).await.unwrap().upload_id
}

fn upload_of(id: &str) -> UploadRef<'_> {
    UploadRef::new(WRITABLE_BUCKET, KEY, id)
}

async fn put_part(pools: &ErasureServerPools, id: &str) -> Result<PartInfo> {
    let mut body = body_of(PART);
    pools.put_object_part(&Ctx::background(), PartRef { upload: upload_of(id), part_id: 1 }, &mut body, Default::default()).await
}

fn is_invalid_upload<T>(answer: &Result<T>) -> bool {
    answer.as_ref().err().is_some_and(|error| find_err::<_, InvalidUploadID>(error).is_some())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_upload_that_only_the_second_pool_holds_is_found_after_the_first_pool_does_not_know_it() {
    let (pools, _) = writable_pools(2, 4);
    let id = start_in(&pools, 1).await;
    let ctx = Ctx::background();

    let part = put_part(&pools, &id).await.expect("the second pool takes the part");
    assert_eq!((part.part_number, part.size), (1, PART.len() as i64));
    let info = pools.get_multipart_info(&ctx, upload_of(&id), Default::default()).await.expect("the second pool knows the upload");
    assert_eq!((info.bucket.as_str(), info.object.as_str()), (WRITABLE_BUCKET, KEY));
    let parts = pools.list_object_parts(&ctx, upload_of(&id), ALL_PARTS, Default::default()).await.expect("the second pool lists its parts");
    assert_eq!(parts.parts.len(), 1);

    pools.abort_multipart_upload(&ctx, upload_of(&id), Default::default()).await.expect("the pool that holds the upload aborts it");
    assert!(is_invalid_upload(&pools.get_multipart_info(&ctx, upload_of(&id), Default::default()).await), "an aborted upload is unknown to every pool");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_upload_of_a_pool_that_is_being_decommissioned_is_answered_as_unknown_by_every_call() {
    let (pools, _) = writable_pools(2, 4);
    let id = start_in(&pools, 1).await;
    decommission(&pools, 1);
    let ctx = Ctx::background();

    assert!(is_invalid_upload(&put_part(&pools, &id).await), "no part goes to a pool that is leaving");
    assert!(is_invalid_upload(&pools.get_multipart_info(&ctx, upload_of(&id), Default::default()).await));
    assert!(is_invalid_upload(&pools.list_object_parts(&ctx, upload_of(&id), ALL_PARTS, Default::default()).await));
    assert!(is_invalid_upload(&pools.abort_multipart_upload(&ctx, upload_of(&id), Default::default()).await));
    assert_eq!(pools.server_pools[1].list_multipart_uploads_exact(&ctx, WRITABLE_BUCKET, KEY).await.unwrap().uploads.len(), 1, "the upload is still where it was");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_first_pool_that_is_being_decommissioned_is_skipped_for_the_upload_of_the_second_pool() {
    let (pools, _) = writable_pools(2, 4);
    let id = start_in(&pools, 1).await;
    decommission(&pools, 0);
    let ctx = Ctx::background();

    put_part(&pools, &id).await.expect("the second pool takes the part");
    pools.get_multipart_info(&ctx, upload_of(&id), Default::default()).await.expect("the second pool answers for the upload");
    assert_eq!(pools.list_object_parts(&ctx, upload_of(&id), ALL_PARTS, Default::default()).await.unwrap().parts.len(), 1);
    pools.abort_multipart_upload(&ctx, upload_of(&id), Default::default()).await.expect("and aborts it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_upload_no_pool_knows_is_answered_as_invalid_by_every_call() {
    let (pools, _) = writable_pools(2, 4);
    let ctx = Ctx::background();

    assert!(is_invalid_upload(&put_part(&pools, UNKNOWN_UPLOAD).await));
    assert!(is_invalid_upload(&pools.get_multipart_info(&ctx, upload_of(UNKNOWN_UPLOAD), Default::default()).await));
    assert!(is_invalid_upload(&pools.list_object_parts(&ctx, upload_of(UNKNOWN_UPLOAD), ALL_PARTS, Default::default()).await));
    assert!(is_invalid_upload(&pools.abort_multipart_upload(&ctx, upload_of(UNKNOWN_UPLOAD), Default::default()).await));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_abort_of_an_upload_of_a_bucket_nobody_made_is_refused_with_the_bucket() {
    let (pools, _) = writable_pools(2, 4);

    let error = pools.abort_multipart_upload(&Ctx::background(), UploadRef::new("nobody-made-this", KEY, UNKNOWN_UPLOAD), Default::default()).await.expect_err("the bucket does not exist");

    assert!(is_err_bucket_not_found(&error), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_completion_whose_caller_holds_the_lock_joins_the_parts_of_the_pool_that_holds_the_upload() {
    let (pools, _) = writable_pools(2, 4);
    let id = start_in(&pools, 1).await;
    let part = put_part(&pools, &id).await.unwrap();
    let parts = vec![CompletePart { part_number: part.part_number, e_tag: part.e_tag, size: part.size, ..Default::default() }];

    let completed = pools.complete_multipart_upload(&Ctx::background(), upload_of(&id), parts, ObjectOptions { no_lock: true, ..Default::default() }).await.expect("the lock of the caller covers the completion");

    assert_eq!((completed.name.as_str(), completed.size), (KEY, PART.len() as i64));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_completion_that_names_no_upload_is_refused() {
    let (pools, _) = writable_pools(2, 4);

    let answer = pools.complete_multipart_upload(&Ctx::background(), upload_of(""), Vec::new(), Default::default()).await;

    assert!(answer.is_err(), "an empty upload id names nothing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_part_copied_from_a_reader_something_else_still_holds_is_uploaded_from_a_private_copy() {
    let (pools, _) = writable_pools(2, 4);
    let id = pools.new_multipart_upload(&Ctx::background(), WRITABLE_BUCKET, KEY, Default::default()).await.unwrap().upload_id;
    let shared = Arc::new(body_of(PART));
    let kept = shared.clone();
    let spec = CopyPartSpec {
        copy: CopySpec {
            src_bucket: WRITABLE_BUCKET,
            src_object: "archive/source.bin",
            dst_bucket: WRITABLE_BUCKET,
            dst_object: KEY,
            src_info: ObjectInfo { put_obj_reader: Some(shared), ..Default::default() },
            src_opts: Default::default(),
            dst_opts: Default::default(),
        },
        upload_id: &id,
        part_id: 1,
        start_offset: 0,
        length: PART.len() as i64,
    };

    let part = pools.copy_object_part(&Ctx::background(), spec).await.expect("the copy reads through a reader of its own");

    assert_eq!((part.part_number, part.size), (1, PART.len() as i64));
    assert_eq!(Arc::strong_count(&kept), 1, "the copy no longer shares the reader of its source");
}

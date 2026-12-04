//! The calls on a multipart upload that are refused before an upload is found: an upload id that is not an id, a name
//! the node has no room for, a lock that is held for longer than the call waits, and a completion whose condition or
//! data movement is judged across the pools first.
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::prelude::*;
use crate::*;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_types::cmd::{BucketNameInvalid, CompletePart, MalformedUploadID};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const KEY: &str = "archive/big.bin";
const PART: &[u8] = b"the only part of the upload, which is the last one";
const ALL_PARTS: PartsPage = PartsPage { part_number_marker: 0, max_parts: 1000 };
/// A well-formed upload ID of the form the server issues, which no pool was ever asked to start.
const UNKNOWN_UPLOAD: &str = "MGYwZTBkMGMtMGIwYS00OTA4LTg3MDYtMDUwNDAzMDIwMTAweDE3MDAwMDAwMDAwMDAwMDAwMDA";
/// Text that no base64 decoder reads.
const MALFORMED_UPLOAD: &str = "this is not an upload id!";

fn impatient(pools: &ErasureServerPools) {
    pools.deps.operation_timeout.timeout.store(std::time::Duration::from_millis(100).as_nanos() as i64, Ordering::SeqCst);
}

fn without_room(_pool: usize, _disk: usize, drive: &mut TestDrive) {
    drive.total_space = 0;
    drive.free_space = 0;
}

fn upload_of(id: &str) -> UploadRef<'_> {
    UploadRef::new(WRITABLE_BUCKET, KEY, id)
}

/// A condition that refuses the write or accepts it, and counts how many times it was asked.
fn condition(asked: Arc<AtomicUsize>, refuses: bool) -> CheckPreconditionFn {
    Arc::new(move |_: ObjectInfo| -> BoxFuture<'static, bool> {
        asked.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move { refuses })
    })
}

/// An upload with one part, started in the second pool of the node, and the list of parts a completion names.
async fn upload_with_a_part(pools: &ErasureServerPools) -> (String, Vec<CompletePart>) {
    let id = pools.server_pools[1].new_multipart_upload(&Ctx::background(), WRITABLE_BUCKET, KEY, Default::default()).await.unwrap().upload_id;
    let mut body = body_of(PART);
    let part = pools.put_object_part(&Ctx::background(), PartRef { upload: upload_of(&id), part_id: 1 }, &mut body, Default::default()).await.unwrap();
    let parts = vec![CompletePart { part_number: part.part_number, e_tag: part.e_tag, size: part.size, ..Default::default() }];
    (id, parts)
}

fn is_timeout(error: &Error) -> bool {
    s3lite_errkit::find::<_, OperationTimedOut>(error).is_some()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_upload_id_that_is_not_an_id_is_refused_by_every_call_before_a_pool_is_asked() {
    let (pools, _) = writable_pools(2, 4);
    let pools: &ErasureServerPools = &pools;
    let ctx = Ctx::background();
    let upload = upload_of(MALFORMED_UPLOAD);
    let mut body = body_of(PART);

    let put = pools.put_object_part(&ctx, PartRef { upload, part_id: 1 }, &mut body, Default::default()).await.err();
    let info = pools.get_multipart_info(&ctx, upload, Default::default()).await.err();
    let list = pools.list_object_parts(&ctx, upload, ALL_PARTS, Default::default()).await.err();
    let abort = pools.abort_multipart_upload(&ctx, upload, Default::default()).await.err();
    let complete = pools.complete_multipart_upload(&ctx, upload, Vec::new(), Default::default()).await.err();

    for (call, refusal) in [("put part", put), ("info", info), ("list parts", list), ("abort", abort), ("complete", complete)] {
        let refusal = refusal.unwrap_or_else(|| panic!("{call} accepted an upload id that is not an id"));
        assert!(s3lite_errkit::find::<_, MalformedUploadID>(&refusal).is_some(), "{call}: {refusal:#}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_copy_of_a_part_from_a_source_the_node_cannot_name_is_refused_before_its_reader_is_taken() {
    let (pools, _) = writable_pools(2, 4);
    let spec = CopyPartSpec {
        copy: CopySpec { src_bucket: "x", src_object: "archive/source.bin", dst_bucket: WRITABLE_BUCKET, dst_object: KEY, src_info: ObjectInfo::default(), src_opts: Default::default(), dst_opts: Default::default() },
        upload_id: UNKNOWN_UPLOAD,
        part_id: 1,
        start_offset: 0,
        length: PART.len() as i64,
    };

    let refusal = pools.copy_object_part(&Ctx::background(), spec).await.err().expect("a bucket name of one letter is no bucket");

    assert!(s3lite_errkit::find::<_, BucketNameInvalid>(&refusal).is_some(), "{refusal:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_part_of_a_node_of_one_pool_that_has_no_room_for_the_name_is_refused_with_that() {
    let (pools, _) = configured_writable_pools(1, 4, without_room);
    let pools: &ErasureServerPools = &pools;
    let mut body = body_of(PART);

    let refusal = pools.put_object_part(&Ctx::background(), PartRef { upload: upload_of(UNKNOWN_UPLOAD), part_id: 1 }, &mut body, Default::default()).await.err().expect("no pool has room for the name");

    assert!(s3lite_errkit::find::<_, StorageFull>(&refusal).is_some(), "{refusal:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn calls_that_wait_for_the_lock_of_an_upload_longer_than_they_may_give_up_and_leave_the_upload_alone() {
    let (pools, _) = writable_pools(2, 4);
    let (id, parts) = upload_with_a_part(&pools).await;
    let held = pools.upload_idns_lock(WRITABLE_BUCKET, KEY, &id);
    let holder = held.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.expect("nobody holds the upload yet");
    impatient(&pools);
    let ctx = Ctx::background();

    let info = pools.get_multipart_info(&ctx, upload_of(&id), Default::default()).await.err();
    let list = pools.list_object_parts(&ctx, upload_of(&id), ALL_PARTS, Default::default()).await.err();
    let abort = pools.abort_multipart_upload(&ctx, upload_of(&id), Default::default()).await.err();
    let complete = pools.complete_multipart_upload(&ctx, upload_of(&id), parts, Default::default()).await.err();
    held.unlock_exclusive(holder);

    for (call, refusal) in [("info", info), ("list parts", list), ("abort", abort), ("complete", complete)] {
        let refusal = refusal.unwrap_or_else(|| panic!("{call} did not wait for the lock"));
        assert!(is_timeout(&refusal), "{call}: {refusal:#}");
    }
    let listed = pools.list_object_parts(&ctx, upload_of(&id), ALL_PARTS, Default::default()).await.expect("the upload is still there");
    assert_eq!(listed.parts.len(), 1, "no call changed the parts of the upload");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_completion_that_waits_for_the_lock_of_its_object_longer_than_it_may_gives_up() {
    let (pools, _) = writable_pools(2, 4);
    let (id, parts) = upload_with_a_part(&pools).await;
    let held = pools.new_object_ns_lock(WRITABLE_BUCKET, &encode_dir_object(KEY));
    let holder = held.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.expect("nobody holds the object yet");
    impatient(&pools);

    let refusal = pools.complete_multipart_upload(&Ctx::background(), upload_of(&id), parts, Default::default()).await.err().expect("the object is locked by another writer");
    held.unlock_exclusive(holder);

    assert!(is_timeout(&refusal), "{refusal:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_condition_of_a_completion_is_judged_once_on_the_name_the_pools_hold_and_then_dropped() {
    let (pools, _) = writable_pools(2, 4);
    let pools: &ErasureServerPools = &pools;
    let mut held = body_of(b"the object the upload replaces");
    pools.server_pools[0].put_object(ObjectRef::new(WRITABLE_BUCKET, KEY), &mut held, Default::default()).await.unwrap();
    let (id, parts) = upload_with_a_part(pools).await;
    let asked = Arc::new(AtomicUsize::new(0));

    let refused = pools.complete_multipart_upload(&Ctx::background(), upload_of(&id), parts.clone(), ObjectOptions { check_precond_fn: Some(condition(asked.clone(), true)), ..Default::default() }).await.err().expect("the condition refuses the completion");
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&refused).is_some(), "{refused:#}");
    assert_eq!(asked.load(Ordering::SeqCst), 1);

    let completed = pools.complete_multipart_upload(&Ctx::background(), upload_of(&id), parts, ObjectOptions { check_precond_fn: Some(condition(asked.clone(), false)), ..Default::default() }).await.expect("the condition accepts the completion");

    assert_eq!((completed.name.as_str(), completed.size), (KEY, PART.len() as i64));
    assert_eq!(asked.load(Ordering::SeqCst), 2, "the pools judged the condition once for each completion and the set did not judge it again");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_completion_that_moves_data_without_the_time_of_what_it_moves_is_refused_and_keeps_its_upload() {
    let (pools, _) = writable_pools(2, 4);
    let (id, parts) = upload_with_a_part(&pools).await;

    let refusal = pools.complete_multipart_upload(&Ctx::background(), upload_of(&id), parts, ObjectOptions { data_movement: true, ..Default::default() }).await.err().expect("a move that carries no time moves nothing");

    assert!(!is_timeout(&refusal), "{refusal:#}");
    let listed = pools.list_object_parts(&Ctx::background(), upload_of(&id), ALL_PARTS, Default::default()).await.expect("the upload is still there");
    assert_eq!(listed.parts.len(), 1);
}

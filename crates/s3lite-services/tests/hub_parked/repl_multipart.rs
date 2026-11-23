//! The replication of an object that was uploaded in parts: it goes to the target as a multipart upload, part by part, and an
//! upload that cannot start, finish or be aborted at the target is reported as it is.
use s3lite_types::cmd::{CompletePart, ObjectInfo};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::{ObjectLayer, PartRef, UploadRef};
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_service_core::cmd::BucketMetadataRegistry;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_replication::bucket_replication::{MustReplicateOptions, must_replicate, schedule_replication};
use s3lite_pools::{ErasureObjectsErasureMultipart1, ErasureObjectsErasureMultipart4, ErasureObjectsErasureMultipart5};
use super::fixture::put_reader;
use super::repl_bed::{Replication, SOURCE};
use s3lite_notify::internal::event::target;
use s3lite_services::internal::bucket::replication;
use s3lite_ctx::Ctx;

const MIB: usize = 1024 * 1024;

fn data(length: usize, seed: u8) -> Vec<u8> {
    (0..length).map(|index| (index as u8).wrapping_mul(13).wrapping_add(seed)).collect()
}

/// An object of the source stored by a multipart upload of the parts.
async fn upload_in_parts(bed: &Replication, object: &str, parts: &[Vec<u8>]) -> ObjectInfo {
    let ctx = Ctx::background();
    let objects = bed.objects();
    let options = || ObjectOptions { versioned: true, ..Default::default() };
    let started = objects.new_multipart_upload(&ctx, SOURCE, object, options()).await.expect("upload");
    let upload = UploadRef::new(SOURCE, object, &started.upload_id);
    let mut complete = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let part_id = index as i32 + 1;
        let stored = objects.put_object_part(&ctx, PartRef { upload, part_id }, put_reader(part), ObjectOptions::default()).await.expect("part");
        complete.push(CompletePart { part_number: part_id, e_tag: stored.e_tag, ..Default::default() });
    }
    objects.complete_multipart_upload(&ctx, upload, complete, options()).await.expect("complete")
}

/// Replicates the object as the PUT request does for a target that replicates synchronously: the call returns when the
/// replication is done.
async fn replicate_now(bed: &Replication, info: ObjectInfo) {
    let ctx = Ctx::background();
    let options = MustReplicateOptions { op_type: replication::OBJECT_REPLICATION_TYPE, ..Default::default() };
    let decision = must_replicate(bed.server.app, &ctx, SOURCE, &info.name, options).await;
    assert!(decision.synchronous(), "the target replicates synchronously");
    schedule_replication(bed.server.app, &ctx, info, decision, replication::OBJECT_REPLICATION_TYPE).await;
}

/// The replication status the source records for the object, once it is not pending any more (at most twenty seconds).
async fn status_of(bed: &Replication, object: &str) -> String {
    let mut status = String::new();
    for _ in 0..400 {
        let info = ObjectLayer::get_object_info(&*bed.objects(), &Ctx::background(), SOURCE, object, ObjectOptions::default()).await.expect("object info");
        status = info.replication_status_internal.split_once('=').map(|(_, status)| status.trim_end_matches(';').to_string()).unwrap_or_default();
        if status == "COMPLETED" || status == "FAILED" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    status
}

async fn synchronous_bed(tag: &str) -> Replication {
    Replication::start_with(tag, |target| target.replication_sync = true).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_uploaded_in_parts_is_replicated_as_a_multipart_upload() {
    let bed = synchronous_bed("repl-mp-flow").await;
    let (first, second) = (data(5 * MIB + 7, 1), data(1000, 2));
    let info = upload_in_parts(&bed, "alpha", &[first.clone(), second.clone()]).await;
    assert_eq!(info.parts.len(), 2);

    replicate_now(&bed, info).await;
    assert_eq!(bed.remote.latest("alpha").expect("the replica").data, [first, second].concat());
    assert_eq!(bed.requests_of("PUT").iter().filter(|request| request.contains("partNumber")).count(), 2, "the parts went one by one: {:?}", bed.requests());
    assert_eq!(status_of(&bed, "alpha").await, "COMPLETED");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_upload_the_target_cannot_start_complete_or_abort_is_reported_failed_and_one_that_fails_a_precondition_is_left_alone() {
    let bed = synchronous_bed("repl-mp-fail").await;
    // the same version is replicated again for every failure: writing it in parts is what takes the time
    let info = upload_in_parts(&bed, "bravo", &[data(5 * MIB + 1, 3), data(10, 4)]).await;
    let post_of = |bed: &Replication| bed.requests_of("POST").iter().filter(|request| request.contains("bravo")).count();

    // the upload does not start: it is asked for a few times
    bed.remote.fail_always_with_query("POST", "/dst/bravo", "uploads", (403, "AccessDenied"));
    replicate_now(&bed, info.clone()).await;
    assert_eq!(status_of(&bed, "bravo").await, "FAILED");
    assert_eq!(post_of(&bed), 3, "{:?}", bed.requests());
    assert!(bed.remote.latest("bravo").is_none());

    // the target has the version already: nothing is uploaded
    bed.remote.clear_failures();
    bed.remote.fail_always_with_query("POST", "/dst/bravo", "uploads", (412, "PreconditionFailed"));
    let before = bed.requests_of("PUT").len();
    replicate_now(&bed, info.clone()).await;
    assert_eq!(bed.requests_of("PUT").len(), before, "no part was sent: {:?}", bed.requests());

    // the completion is refused: the upload is aborted at the target
    bed.remote.clear_failures();
    bed.remote.fail_always_with_query("POST", "/dst/bravo", "uploadId", (403, "AccessDenied"));
    replicate_now(&bed, info.clone()).await;
    assert!(bed.requests_of("DELETE").iter().any(|request| request.contains("bravo") && request.contains("uploadId")), "the upload was aborted: {:?}", bed.requests());

    // the abort is refused as well: it is tried a few times and given up
    bed.remote.fail_always("DELETE", "/dst/bravo", 403, "AccessDenied");
    let before = bed.requests_of("DELETE").len();
    replicate_now(&bed, info).await;
    assert_eq!(bed.requests_of("DELETE").len() - before, 3, "{:?}", bed.requests());
    assert!(bed.remote.latest("bravo").is_none());
}

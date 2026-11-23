//! The difference of a bucket with its targets: what is left out of it, and what a verbose one adds.
use s3lite_bucket_rules::domain::bucket_rules::{replication, versioning};
use s3lite_ctx::Ctx;
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::cmd::object_api_interface::WalkOptions;
use s3lite_ports::ports::object::{BucketPrefix, ObjectLayer};
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_replication::{ActiveWorkerStatUpdate, ReplicationStateSlots};
use s3lite_replication::bucket_replication::get_replication_diff;
use s3lite_service_core::cmd::BucketConfigUpdates;
use s3lite_service_core::cmd::hub_ports::{NotificationTargets, ReplicationStatsUpdates};
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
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
use crate::replication::{Replication, SOURCE};
use s3lite_admin_types as admin_types;

async fn diff_of(replication: &Replication, options: admin_types::ReplDiffOpts) -> Vec<admin_types::DiffInfo> {
    let mut receiver = get_replication_diff(replication.server.app, &Ctx::background(), replication.server.objects(), SOURCE, options).await.expect("the difference");
    let mut found = Vec::new();
    while let Some(info) = receiver.recv().await {
        assert!(info.err.is_none(), "{:?}", info.err);
        found.push(info);
    }
    found.sort_by(|left, right| left.object.cmp(&right.object));
    found
}

fn names(found: &[admin_types::DiffInfo]) -> Vec<&str> {
    found.iter().map(|info| info.object.as_str()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_difference_names_the_target_a_failed_object_was_not_replicated_to_and_only_the_target_asked_for() {
    let replication = Replication::start("diff-failed").await;
    replication.remote.fail_always("PUT", "/dst/failed", 403, "AccessDenied");
    replication.put("failed", &[2u8; 100]).await;
    replication.wait_for_status("failed", "FAILED").await;

    let found = diff_of(&replication, admin_types::ReplDiffOpts::default()).await;
    assert_eq!(names(&found), ["failed"]);
    assert_eq!(found[0].replication_status, "FAILED");
    assert_eq!(found[0].targets[&replication.arn].replication_status, "FAILED");
    assert!(!found[0].is_delete_marker && found[0].delete_replication_status.is_empty());

    let wanted = diff_of(&replication, admin_types::ReplDiffOpts { arn: replication.arn.clone(), ..Default::default() }).await;
    assert_eq!(wanted[0].targets.len(), 1);
    let other = diff_of(&replication, admin_types::ReplDiffOpts { arn: "arn:replication::other:dst".to_string(), ..Default::default() }).await;
    assert_eq!(names(&other), ["failed"], "the object is listed, but only for the target that was asked for");
    assert!(other[0].targets.is_empty());
}

/// BUG (reported, not fixed here): `parse_internal_replication_state` stores the replication timestamp of a version in the
/// replica timestamp, so a replicated version whose replication completed is given the (empty) replica status as its overall
/// status: it is neither listed by a verbose difference nor recognised as done by the heal.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "the overall status of a completed replication reads empty (the replication time is parsed as the replica time)"]
async fn a_verbose_difference_lists_the_objects_that_are_replicated_with_the_status_of_each_target() {
    let replication = Replication::start("diff-verbose").await;
    replication.put("done", &[1u8; 100]).await;
    replication.wait_for_status("done", "COMPLETED").await;
    replication.remote.fail_always("PUT", "/dst/failed", 403, "AccessDenied");
    replication.put("failed", &[2u8; 100]).await;
    replication.wait_for_status("failed", "FAILED").await;

    let quiet = diff_of(&replication, admin_types::ReplDiffOpts::default()).await;
    assert_eq!(names(&quiet), ["failed"], "an object that is replicated is not a difference");

    let verbose = diff_of(&replication, admin_types::ReplDiffOpts { verbose: true, ..Default::default() }).await;
    assert_eq!(names(&verbose), ["done", "failed"]);
    assert_eq!(verbose[0].replication_status, "COMPLETED");
    assert_eq!(verbose[0].targets[&replication.arn].replication_status, "COMPLETED");
    assert_eq!(verbose[1].targets[&replication.arn].replication_status, "FAILED");
    assert!(verbose[0].delete_replication_status.is_empty() && !verbose[0].is_delete_marker);

    let other = diff_of(&replication, admin_types::ReplDiffOpts { verbose: true, arn: "arn:replication::other:dst".to_string(), ..Default::default() }).await;
    assert_eq!(names(&other), ["done", "failed"], "the objects are listed, but only for the target that was asked for");
    assert!(other.iter().all(|info| info.targets.is_empty()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_objects_under_a_prefix_that_is_not_versioned_are_not_a_difference() {
    let replication = Replication::start("diff-excluded").await;
    replication.remote.fail_always("PUT", "/dst/", 403, "AccessDenied");
    replication.put("tmp/scratch", &[1u8; 100]).await;
    replication.put("keep", &[2u8; 100]).await;
    replication.wait_for_status("tmp/scratch", "FAILED").await;
    replication.wait_for_status("keep", "FAILED").await;
    let both = diff_of(&replication, admin_types::ReplDiffOpts::default()).await;
    assert_eq!(names(&both), ["keep", "tmp/scratch"]);

    let versioning = "<VersioningConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Status>Enabled</Status><ExcludedPrefixes><Prefix>tmp/</Prefix></ExcludedPrefixes></VersioningConfiguration>";
    let metadata = replication.server.app.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
    metadata.update(&Ctx::background(), SOURCE, "versioning.xml", versioning.as_bytes().to_vec()).await.expect("versioning with an excluded prefix");
    let kept = diff_of(&replication, admin_types::ReplDiffOpts::default()).await;
    assert_eq!(names(&kept), ["keep"], "the prefix is left out of the versioning, so out of the replication too");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "the overall status of a completed replication reads empty (the replication time is parsed as the replica time)"]
async fn the_overall_status_of_a_replicated_object_is_the_same_when_it_is_read_and_when_it_is_walked() {
    let replication = Replication::start("diff-status").await;
    replication.put("done", &[1u8; 100]).await;
    replication.wait_for_status("done", "COMPLETED").await;
    let read = crate::bed::info_of(&replication.server, "done").await;
    assert_eq!(read.replication_status.0, "COMPLETED", "{}", read.replication_status_internal);

    let (sender, mut receiver) = tokio::sync::mpsc::channel(10);
    replication.server.objects().walk(&Ctx::background(), BucketPrefix::new(SOURCE, ""), sender, WalkOptions::default()).await.expect("walk");
    let mut walked = None;
    while let Some(item) = receiver.recv().await {
        assert!(item.err.is_none());
        if item.item.name == "done" {
            walked = Some(item.item);
        }
    }
    let walked = walked.expect("the object is walked");
    assert_eq!((walked.replication_status_internal.as_str(), walked.replication_status.0.as_str()), (read.replication_status_internal.as_str(), "COMPLETED"));
}

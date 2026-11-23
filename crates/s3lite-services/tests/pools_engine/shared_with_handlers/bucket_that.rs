use crate::env::*;
use s3lite_services::prelude::*;
use s3lite_services::s3_client as s3client;
use s3lite_admin_types as admin_types;
use anyhow::{Error, anyhow};
use s3lite_services::internal::bucket::lifecycle;
use s3lite_services::pkg::env;
use s3lite_services::internal::hash;
use s3lite_time::Timestamp;
use s3lite_services::cmd::{
    AppState, ExpiryBatch, ILM_INCOMPLETE_ERROR, ORCHESTRATED, ServerHTTPAPIStats,
    ServerHTTPStats, ServerProperties, UserAgent, VERSION, ZipIn, bootstrap_trace,
    bootstrap_trace_msg, bosh_marker_present, bucket_drive_state, config_retriable_errors,
    container_marker_present, copy_rewrites_object_data, delete_object_versions, get_helm_version,
    get_user_agent, heal_bucket_local, host_stats, is_dcos, is_kubernetes, is_pcf_tile,
    is_remote_tagging_not_found, is_source_build, list_buckets_local, make_bucket_local,
    multipart_checksum_type, parse_request_token, prepare_multipart_checksum_reader,
    recreate_missing_bucket, srv_version_to_release_time,
};
use std::sync::Arc;
use s3lite_types::cmd::{BucketOptions, InsufficientReadQuorum, StorageError};
use s3lite_etcd::cmd::ConfigError;
use s3lite_ports::cmd::{DeleteBucketOptions, MARK_DELETE, MakeBucketOptions, ObjectOptions};
use s3lite_types::reloc::usage::{DeletedObject, ObjectToDelete, ObjectV};
use s3lite_types::domain::types::{ErasureError, PeerError};
use std::collections::HashMap;
use s3lite_sysio::fsmode::FileMode;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_admin_types::{TRACE_BOOTSTRAP, TraceInfo};
use crate::object_pool::fixture::TestServer;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::erasure::CopyObjectPlan;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use crate::shared_with_handlers::part_upload::options;

// ---------------------------------------------------------------------------------------------------- local bucket calls

#[test]
fn what_a_drive_answers_to_the_lookup_of_a_bucket_is_the_state_of_the_drive_for_the_heal() {
    assert_eq!(bucket_drive_state(None), admin_types::DRIVE_STATE_OK);
    assert_eq!(bucket_drive_state(Some(&Error::new(StorageError::DiskNotFound))), admin_types::DRIVE_STATE_OFFLINE);
    assert_eq!(bucket_drive_state(Some(&Error::new(StorageError::VolumeNotFound))), admin_types::DRIVE_STATE_MISSING);
    assert_eq!(bucket_drive_state(Some(&anyhow!("unexpected data on the drive"))), admin_types::DRIVE_STATE_CORRUPT);
    assert_eq!(bucket_drive_state(Some(&Error::new(StorageError::FaultyDisk))), admin_types::DRIVE_STATE_CORRUPT);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_is_made_again_only_on_the_drives_that_missed_it_and_could_take_it() {
    let server = TestServer::start("shared-recreate").await;
    let ctx = Ctx::background();
    server.make_bucket("present").await;
    let drives = server.app.infra.drives.snapshot();
    assert_eq!(drives.len(), 4);

    // The drives are said to miss a bucket that is there: it cannot be made again and the state stays.
    let all_missing = vec![admin_types::DRIVE_STATE_MISSING; drives.len()];
    assert_eq!(recreate_missing_bucket(&drives, &ctx, "present", &all_missing).await, all_missing);

    // Two of the drives lost it: they get it back, the others are not touched.
    for index in 0..4 {
        std::fs::remove_dir_all(server.drive(0, 0, index).join("present")).unwrap();
    }
    let before = vec![admin_types::DRIVE_STATE_MISSING, admin_types::DRIVE_STATE_MISSING, admin_types::DRIVE_STATE_OK, admin_types::DRIVE_STATE_OK];
    let after = recreate_missing_bucket(&drives, &ctx, "present", &before).await;
    assert_eq!(after, vec![admin_types::DRIVE_STATE_OK; 4]);
    let made = (0..4).filter(|index| server.drive(0, 0, *index).join("present").is_dir()).count();
    assert_eq!(made, 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn healing_with_remove_leaves_alone_a_bucket_that_no_drive_has() {
    let server = TestServer::start("shared-heal-ghost").await;
    let options = admin_types::HealOpts { remove: true, ..Default::default() };
    let result = heal_bucket_local(&server.app.infra.drives, &Ctx::background(), "ghost", options, &server.app.cells.rt.sys_dirs()).await.unwrap();
    assert_eq!((result.bucket.as_str(), result.disk_count), ("ghost", 4));
    assert!(result.before.drives.iter().chain(result.after.drives.iter()).all(|drive| drive.state == admin_types::DRIVE_STATE_MISSING));
    assert_eq!(result.after.drives.len(), 4);
    assert!((0..4).all(|index| !server.drive(0, 0, index).join("ghost").exists()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_forced_creation_of_a_bucket_tolerates_the_drives_that_have_it_and_the_loss_of_one_drive() {
    let server = TestServer::start("shared-make-forced").await;
    let ctx = Ctx::background();
    let forced = MakeBucketOptions { force_create: true, ..Default::default() };
    server.make_bucket("kept").await;
    make_bucket_local(&server.app.infra.drives, &ctx, "kept", forced.clone()).await.unwrap();

    std::fs::remove_dir_all(server.drive(0, 0, 0)).unwrap();
    make_bucket_local(&server.app.infra.drives, &ctx, "fresh", forced).await.unwrap();
    let made = (1..4).filter(|index| server.drive(0, 0, *index).join("fresh").is_dir()).count();
    assert_eq!(made, 3, "the drives that are there have the bucket; the lost one does not stop the creation");

    // A name no drive accepts is not an existing bucket: the creation fails even when it is forced.
    let refused = make_bucket_local(&server.app.infra.drives, &ctx, "ab", MakeBucketOptions { force_create: true, ..Default::default() }).await;
    assert!(refused.is_err());
}

// ------------------------------------------------------------------------------------------------ the expiry of versions

pub(super) fn versioned() -> ObjectOptions {
    ObjectOptions { versioned: true, ..Default::default() }
}

fn version_target(object: &str, version_id: &str) -> ObjectToDelete {
    ObjectToDelete { object_v: ObjectV { object_name: object.to_string(), version_id: version_id.to_string() }, ..Default::default() }
}

fn expiry_events(count: usize) -> Vec<lifecycle::Event> {
    vec![lifecycle::Event { action: lifecycle::DELETE_VERSION_ACTION, rule_id: "expire-old".to_string(), ..Default::default() }; count]
}

#[tokio::test(flavor = "multi_thread")]
async fn the_expiry_of_noncurrent_versions_removes_them_and_counts_what_it_could_not_remove() {
    let server = TestServer::start("shared-expiry").await;
    let ctx = Ctx::background();
    server.objects().make_bucket(&ctx, "versions", MakeBucketOptions { versioning_enabled: true, ..Default::default() }).await.unwrap();
    let oldest = server.put_object_with("versions", "doc", b"one", versioned()).await;
    let newest = server.put_object_with("versions", "doc", b"two", versioned()).await;
    let incomplete = || server.app.ilm.ilm_incomplete.snapshot().values().sum::<i64>();
    assert_eq!(incomplete(), 0);

    // An existing version is removed; a version that is not there is tolerated as already gone.
    let gone = "11111111-1111-4111-8111-111111111111";
    let targets = vec![version_target("doc", &oldest.version_id), version_target("doc", gone)];
    let objects = server.objects();
    delete_object_versions(server.app, &*objects, "versions", targets, &expiry_events(2)).await;
    assert!(server.stat_object("versions", "doc", versioned_at(&oldest.version_id)).await.is_err(), "the old version is gone");
    assert!(server.stat_object("versions", "doc", versioned_at(&newest.version_id)).await.is_ok(), "the other version is untouched");
    assert_eq!(incomplete(), 0, "nothing that is gone already is an incomplete expiry");

    // A bucket that does not exist: the versions may be there, the expiry is incomplete for every one of them.
    let targets = vec![version_target("doc", &oldest.version_id), version_target("other", gone), version_target("third", gone)];
    delete_object_versions(server.app, &*objects, "no-such-bucket", targets, &expiry_events(3)).await;
    assert_eq!(incomplete(), 3, "{:?}", server.app.ilm.ilm_incomplete.snapshot());
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_object_layer_answers_for_each_version_is_a_removal_or_an_expiry_that_is_not_done() {
    let server = TestServer::start("shared-expiry-settle").await;
    let events = expiry_events(4);
    let batch = ExpiryBatch { host: server.app.host_ports(), app: server.app, bucket: "versions", events: &events };
    let targets: Vec<ObjectToDelete> = (0..4).map(|index| version_target(&format!("doc-{index}"), "11111111-1111-4111-8111-111111111111")).collect();
    let deleted: Vec<DeletedObject> = targets.iter().map(|target| DeletedObject { object_name: target.object_name.clone(), version_id: target.version_id.clone(), ..Default::default() }).collect();
    let errs = vec![None, Some(Error::new(StorageError::FileNotFound)), Some(Error::new(StorageError::FileVersionNotFound)), Some(anyhow!("write quorum is lost"))];
    batch.settle(&targets, &deleted, &errs);
    let counted = server.app.ilm.ilm_incomplete.snapshot();
    assert_eq!(counted.values().sum::<i64>(), 1, "only the version that may still be there is an incomplete expiry: {counted:?}");
    assert_eq!(counted[ILM_INCOMPLETE_ERROR], 1);
}

fn versioned_at(version_id: &str) -> ObjectOptions {
    ObjectOptions { versioned: true, version_id: version_id.to_string(), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_that_was_deleted_and_is_made_again_is_listed_once_next_to_the_deleted_ones() {
    let server = TestServer::start("shared-list-deleted").await;
    let ctx = Ctx::background();
    for name in ["again", "gone", "kept"] {
        server.make_bucket(name).await;
    }
    for name in ["again", "gone"] {
        let options = DeleteBucketOptions { sr_delete_op: MARK_DELETE, ..Default::default() };
        server.objects().delete_bucket(&ctx, name, options).await.unwrap();
    }
    // The drives are asked directly: the object layer forgets the deletion of a bucket that is made again.
    make_bucket_local(&server.app.infra.drives, &ctx, "again", MakeBucketOptions::default()).await.unwrap();

    let sys_dirs = server.app.cells.rt.sys_dirs();
    let listed = list_buckets_local(&server.app.infra.drives, &ctx, BucketOptions { deleted: true, ..Default::default() }, &sys_dirs).await.unwrap();
    let mut names: Vec<&str> = listed.iter().map(|bucket| bucket.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["again", "gone", "kept"], "every bucket is listed once");
    let gone = listed.iter().find(|bucket| bucket.name == "gone").unwrap();
    assert!(!gone.deleted.is_zero(), "a bucket that is only deleted carries the time of its deletion");
    let kept = listed.iter().find(|bucket| bucket.name == "kept").unwrap();
    assert!(kept.deleted.is_zero());
}

pub fn embed_file_in_zip(zip_writer: &mut ZipOut, name: &str, data: &[u8], file_mode: FileMode) -> Result<()> {
    // Send profiling data to zip as file
    zip_writer.add(name, file_mode.0, utc_now(), &mut std::io::Cursor::new(data))
}

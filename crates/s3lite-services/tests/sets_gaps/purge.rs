//! The purge barrier of delete markers when the drives fail: a creation that cannot be checked against the records of the
//! barrier is refused, and a purge whose record cannot be written is still a purge.
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{MakeBucketOptions, ObjectOptions};
use s3lite_etcd::cmd::ConfigError;
use s3lite_services::cmd::{PurgeRecord, purge_record_path, read_config};
use s3lite_testkit::drive_faults::{DriveFaults, Op, Rule};
use s3lite_testkit::services_server::TestServer;
use std::sync::Arc;

const BUCKET: &str = "purge-faults";

async fn node(tag: &str) -> (TestServer, Arc<DriveFaults>) {
    let (server, faults) = TestServer::start_faulty(tag).await;
    server.make_bucket_with(BUCKET, MakeBucketOptions { versioning_enabled: true, ..Default::default() }).await;
    (server, faults)
}

fn versioned() -> ObjectOptions {
    ObjectOptions { versioned: true, ..Default::default() }
}

/// An object with a delete marker on top of it: the version of the marker.
async fn marker_over_object(server: &TestServer, object: &str) -> String {
    server.put_object_with(BUCKET, object, b"payload", versioned()).await;
    server.objects().delete_object(&Ctx::background(), BUCKET, object, versioned()).await.expect("a delete marker").version_id
}

/// The purge of the marker as a peer of the replication makes it.
async fn purge_as_peer(server: &TestServer, object: &str, marker: &str) -> anyhow::Result<s3lite_types::cmd::ObjectInfo> {
    let options = ObjectOptions { versioned: true, version_id: marker.to_string(), replication_request: true, ..Default::default() };
    server.objects().delete_object(&Ctx::background(), BUCKET, object, options).await
}

async fn stored_record(server: &TestServer, object: &str, marker: &str) -> Option<PurgeRecord> {
    match read_config(&Ctx::background(), &server.objects(), &purge_record_path(BUCKET, object, marker)).await {
        Ok(buffer) => Some(PurgeRecord::decode(&buffer).expect("a record that can be read")),
        Err(error) if s3lite_errkit::has(&error, &ConfigError::NotFound) => None,
        Err(error) => panic!("the record cannot be read: {error:#}"),
    }
}

fn fail_on_all_drives(faults: &DriveFaults, ops: &[Op]) {
    for drive in 0..4 {
        for op in ops {
            faults.inject(Rule::failing(*op, drive));
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_creation_that_cannot_be_checked_against_the_records_of_the_barrier_is_refused_and_makes_nothing() {
    let (server, faults) = node("purge-check-fails").await;
    let marker = marker_over_object(&server, "doc").await;
    purge_as_peer(&server, "doc", &marker).await.expect("the purge");
    assert!(stored_record(&server, "doc", &marker).await.is_some(), "the purge is remembered");
    let creation = ObjectOptions { versioned: true, version_id: marker.clone(), delete_marker: true, replication_request: true, ..Default::default() };

    fail_on_all_drives(&faults, &[Op::ReadVersion, Op::ReadXl]);
    let refused = server.objects().delete_object(&Ctx::background(), BUCKET, "doc", creation).await;
    faults.clear();

    assert!(refused.is_err(), "the answer of the barrier is not known, so the creation does not go on");
    let latest = server.objects().get_object_info(&Ctx::background(), BUCKET, "doc", ObjectOptions::default()).await.expect("the data version");
    assert!(!latest.delete_marker, "no marker was made");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_whose_record_cannot_be_written_is_still_done_and_leaves_no_record() {
    let (server, faults) = node("purge-record-fails").await;
    let marker = marker_over_object(&server, "doc").await;

    fail_on_all_drives(&faults, &[Op::RenameData]);
    let purged = purge_as_peer(&server, "doc", &marker).await;
    faults.clear();

    assert!(purged.expect("the purge goes through").delete_marker);
    assert!(stored_record(&server, "doc", &marker).await.is_none(), "the record was not written: that is logged, not returned");
    let latest = server.objects().get_object_info(&Ctx::background(), BUCKET, "doc", ObjectOptions::default()).await.expect("the data version");
    assert!(!latest.delete_marker, "the marker is gone");
}

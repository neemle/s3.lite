//! What a replicated bucket delete may remove: nothing a peer site still holds because of what a status says, nothing
//! because a peer names a bucket, and nothing but empty directories on the site itself.
use super::server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use crate::cmd::api_v1::SiteRpc;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{BucketOptions, DeleteBucketOptions, MARK_DELETE, MakeBucketOptions, ObjectOptions, SrBucketDelete};
use s3lite_sitepb::{SiteBackend, pb};
use s3lite_types::cmd::BucketNotEmpty;
use std::path::PathBuf;

const BUCKET: &str = "records";
const OBJECT: &str = "kept";

fn site(name: &str, server: &TestServer) -> serde_json::Value {
    serde_json::json!({"name": name, "endpoints": format!("http://{}", server.address()), "accessKey": ROOT_ACCESS_KEY, "secretKey": ROOT_SECRET_KEY})
}

async fn joined_pair(tag: &str) -> (TestServer, TestServer) {
    let first = TestServer::start_listening(&format!("{tag}-first")).await;
    let second = TestServer::start_listening(&format!("{tag}-second")).await;
    let joined = first.put("/api/v1/site-replication", serde_json::json!([site("alpha", &first), site("beta", &second)]).to_string()).await;
    assert_eq!(joined.status, 200, "{}", joined.text());
    assert_eq!(joined.json()["success"], true, "{}", joined.text());
    (first, second)
}

async fn holds(server: &TestServer, object: &str) -> bool {
    server.objects().get_object_info(&Ctx::background(), BUCKET, object, ObjectOptions::default()).await.is_ok()
}

async fn has_bucket(server: &TestServer) -> bool {
    server.objects().get_bucket_info(&Ctx::background(), BUCKET, BucketOptions::default()).await.is_ok()
}

/// A delete as the site commits it, which the peer has not heard of.
async fn delete_here(server: &TestServer) -> anyhow::Result<()> {
    let options = DeleteBucketOptions { sr_delete_op: MARK_DELETE, ..Default::default() };
    server.objects().delete_bucket(&Ctx::background(), BUCKET, options).await
}

#[tokio::test(flavor = "multi_thread")]
async fn healing_after_a_delete_keeps_what_a_peer_wrote_into_the_bucket_meanwhile() {
    let (first, second) = joined_pair("delete-heal-written").await;
    let options = MakeBucketOptions { versioning_enabled: true, ..Default::default() };
    first.objects().make_bucket(&Ctx::background(), BUCKET, options.clone()).await.expect("bucket");
    first.app.repl.site_replication_sys.make_bucket_hook(BUCKET, options).await.expect("the peer makes the bucket");
    delete_here(&first).await.expect("the empty bucket is deleted");
    second.put_object(BUCKET, OBJECT, b"written while the sites were apart").await;

    first.app.repl.site_replication_sys.heal_buckets(&first.objects()).await.expect("healing");

    assert!(holds(&second, OBJECT).await, "the object of the peer is kept");
}

#[tokio::test(flavor = "multi_thread")]
async fn healing_after_a_delete_keeps_a_bucket_of_the_same_name_that_a_peer_made_itself() {
    let (first, second) = joined_pair("delete-heal-other").await;
    second.make_bucket(BUCKET).await;
    second.put_object(BUCKET, OBJECT, b"of another bucket").await;
    first.make_bucket(BUCKET).await;
    delete_here(&first).await.expect("the empty bucket is deleted");

    first.app.repl.site_replication_sys.heal_buckets(&first.objects()).await.expect("healing");

    assert!(holds(&second, OBJECT).await, "the object of the peer is kept");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_only_names_a_bucket_does_not_delete_it() {
    let (_first, second) = joined_pair("delete-by-name").await;
    second.make_bucket(BUCKET).await;
    let rpc = SiteRpc { host: second.app.host_ports(), app: second.app };
    let named = |operation: &str| pb::BucketOpRequest { bucket: BUCKET.to_string(), operation: operation.to_string(), ..Default::default() };

    assert!(rpc.bucket_op(named("delete-bucket")).await.is_err(), "a delete without the identity of the bucket");
    assert!(has_bucket(&second).await, "the empty bucket is kept");
    second.put_object(BUCKET, OBJECT, b"data").await;
    assert!(rpc.bucket_op(named("force-delete-bucket")).await.is_err(), "a force delete");
    assert!(holds(&second, OBJECT).await, "the object is kept");
}

/// A file of an upload in flight: it is in the volume of the bucket on the given drives, and no listing shows it.
async fn server_with_unlisted_file(tag: &str, drives: usize) -> (TestServer, Vec<PathBuf>) {
    let server = TestServer::start(tag).await;
    server.make_bucket(BUCKET).await;
    let paths = server.app.cells.rt.endpoints.read().local_disks_paths();
    let files: Vec<PathBuf> = paths.iter().take(drives).map(|drive| PathBuf::from(drive).join(BUCKET).join("in-flight").join("part.1")).collect();
    for file in &files {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, b"acknowledged bytes").unwrap();
    }
    (server, files)
}

async fn assert_site_delete_keeps(server: &TestServer, files: &[PathBuf]) {
    let error = delete_here(server).await.expect_err("the bucket still holds a file");

    assert!(s3lite_errkit::find::<_, BucketNotEmpty>(&error).is_some(), "{error:#}");
    assert!(files.iter().all(|file| file.exists()), "the files are kept");
    assert!(has_bucket(server).await, "the bucket is kept");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_delete_removes_empty_directories_only() {
    let (server, files) = server_with_unlisted_file("delete-unlisted", 4).await;

    assert_site_delete_keeps(&server, &files).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_delete_keeps_the_bucket_when_one_drive_still_holds_a_file() {
    let (server, files) = server_with_unlisted_file("delete-unlisted-one", 1).await;

    assert_site_delete_keeps(&server, &files).await;
    let paths = server.app.cells.rt.endpoints.read().local_disks_paths();
    assert!(paths.iter().all(|drive| PathBuf::from(drive).join(BUCKET).is_dir()), "every drive has the bucket again");
}

/// A bucket both sites have as one: made on the first and, through the hook, on the second.
async fn replicated_bucket(server: &TestServer, options: MakeBucketOptions) {
    server.objects().make_bucket(&Ctx::background(), BUCKET, options.clone()).await.expect("bucket");
    server.app.repl.site_replication_sys.make_bucket_hook(BUCKET, options).await.expect("the peer makes the bucket");
}

/// The delete of a bucket as the S3 call of a client carries it out, up to telling the peers.
async fn commit_delete(server: &TestServer) {
    let scope = server.app.repl.site_replication_sys.bucket_delete_scope().await.expect("scope");
    let options = DeleteBucketOptions { sr_delete_op: MARK_DELETE, sr_delete: Some(SrBucketDelete::local(scope)), ..Default::default() };
    server.objects().delete_bucket(&Ctx::background(), BUCKET, options).await.expect("the empty bucket is deleted");
}

async fn tell_peers(server: &TestServer) -> anyhow::Result<()> {
    server.app.repl.site_replication_sys.delete_bucket_hook(BUCKET, false).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_committed_delete_removes_the_empty_bucket_of_the_peer() {
    let (first, second) = joined_pair("delete-told").await;
    replicated_bucket(&first, MakeBucketOptions::default()).await;

    commit_delete(&first).await;
    tell_peers(&first).await.expect("the peer deletes the bucket");

    assert!(!has_bucket(&second).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_a_peer_refused_is_told_again_by_healing_until_it_is_done() {
    let (first, second) = joined_pair("delete-retried").await;
    replicated_bucket(&first, MakeBucketOptions::default()).await;
    second.put_object(BUCKET, OBJECT, b"data").await;

    commit_delete(&first).await;
    assert!(tell_peers(&first).await.is_err(), "the peer holds data");
    assert!(holds(&second, OBJECT).await, "the object of the peer is kept");

    let removed = second.objects().delete_object(&Ctx::background(), BUCKET, OBJECT, ObjectOptions::default()).await;
    removed.expect("object removed");
    first.app.repl.site_replication_sys.heal_buckets(&first.objects()).await.expect("healing");

    assert!(!has_bucket(&second).await, "the delete is carried out once the bucket is empty");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_of_one_bucket_keeps_another_one_of_the_same_name() {
    let (first, second) = joined_pair("delete-identity").await;
    second.make_bucket(BUCKET).await;
    first.make_bucket(BUCKET).await;

    commit_delete(&first).await;

    assert!(tell_peers(&first).await.is_err(), "the peer's bucket was made at another time");
    assert!(has_bucket(&second).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_delete_keeps_a_bucket_with_object_lock() {
    let (first, second) = joined_pair("delete-locked").await;
    replicated_bucket(&first, MakeBucketOptions { lock_enabled: true, versioning_enabled: true, ..Default::default() }).await;

    commit_delete(&first).await;

    assert!(tell_peers(&first).await.is_err(), "a bucket with object lock stays at the peer");
    assert!(has_bucket(&second).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_whose_marker_cannot_be_queued_still_cleans_the_metadata_of_the_bucket() {
    let (first, _second) = joined_pair("delete-marker").await;
    replicated_bucket(&first, MakeBucketOptions::default()).await;
    let meta = first.objects().sys_dirs().meta().to_string();
    let drives: Vec<PathBuf> = first.app.cells.rt.endpoints.read().local_disks_paths().iter().map(PathBuf::from).collect();
    let metadata = |drive: &PathBuf| drive.join(&meta).join("buckets").join(BUCKET);
    assert!(drives.iter().all(|drive| metadata(drive).is_dir()), "the bucket has its metadata on every drive");
    // The queue of deleted buckets cannot be made: a file sits where its directory belongs.
    for drive in &drives {
        let queue = drive.join(&meta).join("buckets").join(".deleted");
        let _ = std::fs::remove_dir_all(&queue);
        std::fs::write(&queue, b"in the way").unwrap();
    }

    let scope = first.app.repl.site_replication_sys.bucket_delete_scope().await.expect("scope");
    let options = DeleteBucketOptions { sr_delete_op: MARK_DELETE, sr_delete: Some(SrBucketDelete::local(scope)), ..Default::default() };
    let error = first.objects().delete_bucket(&Ctx::background(), BUCKET, options).await;

    assert!(error.is_err(), "the failure to queue the delete is reported");
    assert!(!has_bucket(&first).await, "the bucket is gone");
    assert!(drives.iter().all(|drive| !metadata(drive).exists()), "no metadata of the deleted bucket is left behind");
}

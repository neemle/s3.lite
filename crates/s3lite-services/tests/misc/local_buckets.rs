//! The bucket calls on the local drives of a node (what the peers ask of each other): make, info, listing, delete and heal.
use crate::node::drive_paths;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{DeleteBucketOptions, MakeBucketOptions};
use s3lite_services::admin_types::{self, HealOpts};
use anyhow::anyhow;
use s3lite_config::internal::config::drive;
use s3lite_erasure::env::EngineHost;
use s3lite_metacache::host::MetacacheHost;
use s3lite_pools::{
    delete_bucket_local, get_bucket_info_local, heal_bucket_local, list_buckets_local,
    make_bucket_local,
};
use s3lite_ports::cmd::engine_vocab::MARK_DELETE;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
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
use s3lite_testkit::services_server::TestServer;
use s3lite_types::cmd::{BucketInfo, BucketOptions};

async fn make(server: &TestServer, name: &str, force_create: bool) -> anyhow::Result<()> {
    make_bucket_local(&server.app.infra.drives, &Ctx::background(), name, MakeBucketOptions { force_create, ..Default::default() }).await
}

async fn info(server: &TestServer, name: &str, deleted: bool) -> anyhow::Result<BucketInfo> {
    get_bucket_info_local(&server.app.infra.drives, &Ctx::background(), name, BucketOptions { deleted, ..Default::default() }, &server.app.cells.rt.sys_dirs()).await
}

async fn remove(server: &TestServer, name: &str) -> anyhow::Result<()> {
    delete_bucket_local(&server.app.infra.drives, &Ctx::background(), name, DeleteBucketOptions::default()).await
}

/// The deletion of the object layer of a site replication site: the bucket is kept as a deleted bucket until the sites agree.
async fn delete_through_object_layer(server: &TestServer, name: &str) {
    server.objects().delete_bucket(&Ctx::background(), name, DeleteBucketOptions { sr_delete_op: MARK_DELETE, ..Default::default() }).await.expect("delete");
}

fn on_every_drive(server: &TestServer, name: &str) -> Vec<bool> {
    drive_paths(server).iter().map(|drive| drive.join(name).is_dir()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_is_made_on_every_drive_and_not_made_twice() {
    let server = TestServer::start("local-make").await;
    make(&server, "fresh", false).await.unwrap();
    assert_eq!(on_every_drive(&server, "fresh"), vec![true; 4]);
    assert!(make(&server, "fresh", false).await.is_err(), "the bucket exists");
    make(&server, "fresh", true).await.expect("a forced creation tolerates it");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_is_removed_from_every_drive() {
    let server = TestServer::start("local-remove").await;
    make(&server, "short-lived", false).await.unwrap();
    remove(&server, "short-lived").await.unwrap();
    assert_eq!(on_every_drive(&server, "short-lived"), vec![false; 4]);
    assert!(remove(&server, "short-lived").await.is_err(), "there is nothing left to remove");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_info_of_a_bucket_names_it_and_a_deleted_one_is_found_when_asked_for() {
    let server = TestServer::start("local-info").await;
    make(&server, "fresh", false).await.unwrap();
    let found = info(&server, "fresh", false).await.unwrap();
    assert_eq!(found.name, "fresh");
    assert!(info(&server, "unknown", false).await.is_err());
    delete_through_object_layer(&server, "fresh").await;
    assert_eq!(on_every_drive(&server, "fresh"), vec![false; 4]);
    assert!(info(&server, "fresh", false).await.is_err(), "a deleted bucket is gone");
    let deleted = info(&server, "fresh", true).await.unwrap();
    assert_eq!(deleted.name, "fresh");
    assert!(!deleted.deleted.is_zero(), "the time of the deletion is reported");
    assert!(info(&server, "never-existed", true).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_listing_names_the_buckets_and_the_deleted_ones_on_request() {
    let server = TestServer::start("local-list").await;
    make(&server, "kept", false).await.unwrap();
    make(&server, "dropped", false).await.unwrap();
    delete_through_object_layer(&server, "dropped").await;
    let list = |deleted: bool| {
        let drives = &server.app.infra.drives;
        let sys_dirs = server.app.cells.rt.sys_dirs();
        async move {
            let mut names: Vec<(String, bool)> = list_buckets_local(drives, &Ctx::background(), BucketOptions { deleted, ..Default::default() }, &sys_dirs)
                .await
                .unwrap()
                .into_iter()
                .map(|bucket| (bucket.name, !bucket.deleted.is_zero()))
                .collect();
            names.sort();
            names
        }
    };
    assert_eq!(list(false).await, vec![("kept".to_string(), false)]);
    assert_eq!(list(true).await, vec![("dropped".to_string(), true), ("kept".to_string(), false)]);
}

async fn heal(server: &TestServer, name: &str, options: HealOpts) -> admin_types::HealResultItem {
    heal_bucket_local(&server.app.infra.drives, &Ctx::background(), name, options, &server.app.cells.rt.sys_dirs()).await.expect("heal")
}

/// The states of the drives, in the order of the drives (which drive of the node is first is not the test's business):
/// sorted, so that a lost drive is the one "missing" among the others.
fn states(drives: &[admin_types::HealDriveInfo]) -> Vec<&str> {
    let mut states: Vec<&str> = drives.iter().map(|drive| drive.state.as_str()).collect();
    states.sort_unstable();
    states
}

#[tokio::test(flavor = "multi_thread")]
async fn healing_a_bucket_makes_it_again_on_the_drive_that_lost_it() {
    let server = TestServer::start("local-heal").await;
    make(&server, "healed", false).await.unwrap();
    std::fs::remove_dir_all(drive_paths(&server)[0].join("healed")).unwrap();
    let result = heal(&server, "healed", HealOpts::default()).await;
    assert_eq!((result.bucket.as_str(), result.disk_count, result.set_count), ("healed", 4, -1));
    assert_eq!(states(&result.before.drives), ["missing", "ok", "ok", "ok"]);
    assert_eq!(states(&result.after.drives), ["ok"; 4]);
    assert_eq!(on_every_drive(&server, "healed"), vec![true; 4]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dry_run_heals_nothing() {
    let server = TestServer::start("local-heal-dry").await;
    make(&server, "healed", false).await.unwrap();
    std::fs::remove_dir_all(drive_paths(&server)[0].join("healed")).unwrap();
    let result = heal(&server, "healed", HealOpts { dry_run: true, ..Default::default() }).await;
    assert!(result.before.drives.is_empty() && result.after.drives.is_empty());
    assert_eq!(on_every_drive(&server, "healed"), vec![false, true, true, true]);
}

#[tokio::test(flavor = "multi_thread")]
async fn healing_with_remove_deletes_the_bucket_where_it_is_found() {
    let server = TestServer::start("local-heal-remove").await;
    make(&server, "dangling", false).await.unwrap();
    std::fs::remove_dir_all(drive_paths(&server)[0].join("dangling")).unwrap();
    let result = heal(&server, "dangling", HealOpts { remove: true, ..Default::default() }).await;
    assert_eq!(states(&result.after.drives), ["missing", "ok", "ok", "ok"], "the state is the one found: nothing was recreated");
    assert_eq!(on_every_drive(&server, "dangling"), vec![false; 4]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_reserved_bucket_is_never_looked_up_on_the_drives() {
    let server = TestServer::start("local-heal-reserved").await;
    let result = heal(&server, s3lite_kernel::domain::kernel::objnames::SYS_RESERVED_BUCKET, HealOpts::default()).await;
    assert_eq!(states(&result.before.drives), ["ok"; 4]);
}

//! A native restore on pools of which the pool of the version is being decommissioned: nothing is restored into a pool
//! that no longer takes writes.
use super::fixture::TestServer;
use s3lite_pools::pool_admin_types::PoolSpaceInfo;
use s3lite_ports::cmd::object_api_interface::{ObjectOptions, TransitionOptions};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef};
use s3lite_service_core::cmd::{ObjectIO, pools};
use s3lite_service_core::cmd::hub_ports::PoolDecommissionControl;
use s3lite_tier::{CloudTier, TierSlot, WarmBackendAzure};
use s3lite_types::cmd::ObjectInfo;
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
use object_store::memory::InMemory;
use s3lite_ctx::Ctx;
use s3lite_types::cmd::{RestoreError, VersionNotFound};
use s3lite_types::reloc::ilm::RestoreObjectRequest;
use std::sync::Arc;

const TIER: &str = "COLD";

fn install_tier(server: &TestServer) {
    let store = Arc::new(InMemory::new());
    let driver = WarmBackendAzure { tier: CloudTier { store, bucket: "remote".into(), prefix: "tier".into(), storage_class: String::new() } };
    server.app.tiers.tier_config_mgr.concrete_manager().drivercache.write().insert(TIER.to_string(), Arc::new(driver));
}

/// A transitioned object on two pools; the index of the pool that holds it.
async fn transitioned_object(server: &TestServer) -> (ObjectInfo, usize) {
    server.make_bucket("bucket").await;
    install_tier(server);
    server.put_object("bucket", "key", &vec![7u8; 100_000]).await;
    let info = server.stat_object("bucket", "key", ObjectOptions::default()).await.unwrap();
    let options = ObjectOptions { m_time: info.mod_time, transition: TransitionOptions { tier: TIER.to_string(), e_tag: info.e_tag.clone(), ..Default::default() }, ..Default::default() };
    server.objects().transition_object(&Ctx::background(), "bucket", "key", options).await.unwrap();
    let holder = (0..2).find(|pool| server.drive(*pool, 0, 0).join("bucket").join("key").exists()).expect("the pool of the object");
    (server.stat_object("bucket", "key", ObjectOptions::default()).await.unwrap(), holder)
}

fn restore_options() -> ObjectOptions {
    let request = Arc::new(RestoreObjectRequest { days: 1, ..Default::default() });
    ObjectOptions { transition: TransitionOptions { restore_request: Some(request), ..Default::default() }, ..Default::default() }
}

fn suspend(server: &TestServer, pool: usize) {
    server.pools().pool_meta.write().decommission(pool, PoolSpaceInfo { free: 40, total: 100, used: 60 }).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_only_a_decommissioned_pool_holds_cannot_be_posted() {
    let server = TestServer::start_pools("restore-suspended-post", 2).await;
    let (info, holder) = transitioned_object(&server).await;
    suspend(&server, holder);
    let error = server.pools().restore_request(&Ctx::background(), ObjectRef::new("bucket", "key"), restore_options(), info).await.err().expect("no pool takes the restore");
    assert!(s3lite_errkit::find::<_, VersionNotFound>(&error).is_some(), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_attempt_whose_pool_is_decommissioned_meanwhile_is_superseded() {
    let server = TestServer::start_pools("restore-suspended-attempt", 2).await;
    let (info, holder) = transitioned_object(&server).await;
    let pools = server.pools();
    let status = pools.restore_request(&Ctx::background(), ObjectRef::new("bucket", "key"), restore_options(), info).await.expect("post");
    let attempt = status.attempt.clone().expect("a new attempt");
    suspend(&server, holder);
    let mut options = restore_options();
    options.transition.attempt = Some(Arc::new(attempt));
    let (index, error) = pools.restore_pool_idx(&Ctx::background(), "bucket", "key", &options).await;
    assert_eq!(index, -1);
    assert!(s3lite_errkit::has(&error.expect("refused"), &RestoreError::RestoreSuperseded));
    status.owner.as_ref().expect("owner").release();
}

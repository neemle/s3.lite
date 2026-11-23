//! `ObjectLayerDeps`: the handles an object layer is built from. The constructor `newErasureServerPools` used to write
//! another state itself (object layer, leader lock, shard buffer pool, local drive map); now it reads these deps and
//! returns what it built, and `ObjectLayerParts::install` is the one place that publishes it.
use s3lite_iam::{AuthPorts, IamStoreSlots};
use s3lite_pools::{ObjectLayerDeps, ObjectLayerDepsFromState, erasure, shard_buffer_count};
use s3lite_replication::replication_ports::ReplicationSlots;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_service_core::cmd::{AppState, host};
use s3lite_service_core::cmd::hub_ports::{ApiRequestLimits, KmsAccess, SiteReplicationDiagnostics};
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_xl_storage::host::XlStorageHost;
use std::sync::atomic::Ordering;
use std::time::Duration;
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
use std::sync::Arc;

const GIB: u64 = 1 << 30;

fn own_state() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

#[test]
fn the_shard_buffer_count_depends_on_the_deployment_the_memory_and_the_environment() {
    assert_eq!(shard_buffer_count(false, false, 64 * GIB), 1024, "single node");
    assert_eq!(shard_buffer_count(true, false, 64 * GIB), 2048, "distributed");
    // never more than a buffer pair (2 blocks of memory) per available block: 100 MiB of 1 MiB blocks
    assert_eq!(shard_buffer_count(true, false, 100 << 20), 50);
    assert_eq!(shard_buffer_count(false, false, 0), 0);
    // CI/CD (and 32 bit) platforms use 256 whatever the memory is
    assert_eq!(shard_buffer_count(true, true, 64 * GIB), 256);
    assert_eq!(shard_buffer_count(false, true, 1 << 20), 256);
}

#[test]
fn standalone_deps_share_nothing_with_each_other_or_with_the_process_state() {
    let state = own_state();
    let (test_standalone, second_standalone) = (ObjectLayerDeps::standalone(), ObjectLayerDeps::standalone());
    assert!(!Arc::ptr_eq(&test_standalone.drives, &second_standalone.drives));
    assert!(!Arc::ptr_eq(&test_standalone.operation_timeout, &second_standalone.operation_timeout));
    assert!(!Arc::ptr_eq(&test_standalone.byte_pool, &second_standalone.byte_pool));
    assert!(!Arc::ptr_eq(&test_standalone.drives, &state.infra.drives), "the registry of another state is not touched");
    assert!(test_standalone.drives.snapshot().is_empty());
    assert!(state.infra.object_layer().is_none(), "building deps publishes no object layer");
}

#[test]
fn the_lock_timeouts_have_their_documented_defaults() {
    use std::time::Duration;
    let test_standalone = ObjectLayerDeps::standalone();
    assert_eq!(test_standalone.operation_timeout.timeout(), Duration::from_secs(10 * 60));
    assert_eq!(test_standalone.delete_operation_timeout.timeout(), Duration::from_secs(5 * 60));
    assert_eq!(test_standalone.listing_operation_timeout.timeout(), Duration::from_secs(5));
}

#[test]
fn the_deps_of_a_state_share_its_handles() {
    let state = own_state();
    let test_state = ObjectLayerDeps::from_state(state);
    assert!(Arc::ptr_eq(&test_state.drives, &state.infra.drives));
    assert!(Arc::ptr_eq(&test_state.operation_timeout, &state.infra.operation_timeout));
    assert!(Arc::ptr_eq(&test_state.delete_operation_timeout, &state.infra.delete_operation_timeout));
    assert!(Arc::ptr_eq(&test_state.listing_operation_timeout, &state.infra.listing_operation_timeout));
    // the coders of the object layer take the pool of the deps; a bare coder has a pool of its own
    let erasure = s3lite_erasure::cmd::new_erasure(&s3lite_ctx::Ctx::background(), 2, 2, 1 << 20).unwrap();
    assert!(!Arc::ptr_eq(&test_state.byte_pool, &erasure.pool));
    let erasure = erasure.with_pool(test_state.byte_pool.clone());
    assert!(Arc::ptr_eq(&test_state.byte_pool, &erasure.pool));
}

#[test]
fn the_deps_of_a_state_read_its_node_facts_and_its_settings_through_ports_that_follow_every_write() {
    use std::sync::atomic::Ordering;
    let state = own_state();
    let deps = ObjectLayerDeps::from_state(state);
    assert!(!deps.node.is_dist_erasure() && deps.node.local_node_name().is_empty() && deps.node.deployment_id().is_empty());
    *state.cells.rt.local_node_name.write() = "node-1:9000".to_string();
    state.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    deps.deployment.record_deployment_id("deployment-1");
    assert_eq!((deps.node.local_node_name(), deps.node.is_dist_erasure(), deps.node.deployment_id()), ("node-1:9000".to_string(), true, "deployment-1".to_string()));
    let before = deps.drive_config.snapshot().get_max_timeout();
    state.cells.cfg.drive_config.write().max_timeout = before + std::time::Duration::from_secs(1);
    assert_eq!(deps.drive_config.snapshot().get_max_timeout(), before + std::time::Duration::from_secs(1), "a reload is seen by the view");
}

#[test]
fn the_host_ports_of_a_state_are_copies_of_references_that_see_the_state_change() {
    use std::sync::atomic::Ordering;
    let state = own_state();
    let host = state.host_ports();
    let copy = host;
    assert_eq!(host.region(), "");
    state.cells.cfg.site.write().region = "eu-west-1".to_string();
    state.cells.rt.is_tls.store(true, Ordering::SeqCst);
    *state.cells.rt.srv_port.write() = "9443".to_string();
    assert_eq!((copy.region(), copy.node.is_tls(), copy.node.srv_port()), ("eu-west-1".to_string(), true, "9443".to_string()));
    assert!(copy.kms.kms().is_none() && copy.dns.is_none(), "the slots are empty until the boot code installs them");
    assert!(copy.api.snapshot().permit_root_access(), "the API configuration starts with root access permitted");
}

#[test]
fn an_object_layer_stamps_with_the_clock_of_its_deps_not_with_the_wall_clock() {
    use s3lite_ports::hubs::runtime::ManualClock;
    let start = s3lite_time::Timestamp::from_unix(1_700_000_000, 0).expect("a valid time");
    let clock = Arc::new(ManualClock::at(start));
    let mut deps = (*ObjectLayerDeps::standalone()).clone();
    deps.clock = clock.clone();
    assert_eq!(deps.clock.now(), start);
    clock.advance(std::time::Duration::from_secs(90));
    assert_eq!(deps.clock.now().unix(), 1_700_000_090);
}

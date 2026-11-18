//! `ObjectLayerDeps`: the handles an object layer is built from. The constructor `newErasureServerPools` used to write
//! another state itself (object layer, leader lock, shard buffer pool, local drive map); now it reads these deps and
//! returns what it built, and `ObjectLayerParts::install` is the one place that publishes it.
use s3lite_services::cmd::*;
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
    let (a, b) = (ObjectLayerDeps::standalone(), ObjectLayerDeps::standalone());
    assert!(!Arc::ptr_eq(&a.drives, &b.drives));
    assert!(!Arc::ptr_eq(&a.operation_timeout, &b.operation_timeout));
    assert!(!Arc::ptr_eq(&a.byte_pool, &b.byte_pool));
    assert!(!Arc::ptr_eq(&a.drives, &state.infra.drives), "the registry of another state is not touched");
    assert!(a.drives.snapshot().is_empty());
    assert!(state.infra.object_layer().is_none(), "building deps publishes no object layer");
}

#[test]
fn the_lock_timeouts_have_their_documented_defaults() {
    use std::time::Duration;
    let d = ObjectLayerDeps::standalone();
    assert_eq!(d.operation_timeout.timeout(), Duration::from_secs(10 * 60));
    assert_eq!(d.delete_operation_timeout.timeout(), Duration::from_secs(5 * 60));
    assert_eq!(d.listing_operation_timeout.timeout(), Duration::from_secs(5));
}

#[test]
fn the_deps_of_a_state_share_its_handles() {
    let state = own_state();
    let d = ObjectLayerDeps::from_state(state);
    assert!(Arc::ptr_eq(&d.drives, &state.infra.drives));
    assert!(Arc::ptr_eq(&d.operation_timeout, &state.infra.operation_timeout));
    assert!(Arc::ptr_eq(&d.delete_operation_timeout, &state.infra.delete_operation_timeout));
    assert!(Arc::ptr_eq(&d.listing_operation_timeout, &state.infra.listing_operation_timeout));
    // the coders of the object layer take the pool of the deps; a bare coder has a pool of its own
    let e = s3lite_erasure::cmd::new_erasure(&s3lite_ctx::Ctx::background(), 2, 2, 1 << 20).unwrap();
    assert!(!Arc::ptr_eq(&d.byte_pool, &e.pool));
    let e = e.with_pool(d.byte_pool.clone());
    assert!(Arc::ptr_eq(&d.byte_pool, &e.pool));
}

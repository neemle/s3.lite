//! The parts a node is built from as the composition code publishes them: the leader lock, the pools handle, the
//! storage host of the drives and the object layer, in the process state every other crate reads.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::*;
use s3lite_ctx::Ctx;
use std::sync::Arc;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_started_node_publishes_its_leader_lock_its_pools_and_its_object_layer() {
    let (pools, _drives) = writable_pools(1, 4);
    let ctx = Ctx::background();
    let app = pools.deps.app;
    let leader_lock = pools.clone().start(&ctx, &pools.deps).await;

    let objects = ObjectLayerParts { objects: pools.clone(), leader_lock: leader_lock.clone() }.install(app);

    let published_lock = app.infra.leader_lock.read().clone().expect("the node published the leader lock of its pools");
    assert!(Arc::ptr_eq(&published_lock, &leader_lock), "the leader lock in the process state is the one built over the pools of this node");
    assert!(app.infra.pools.read().is_some(), "the node published the pools handle the narrow ports are taken from");
    assert!(app.infra.xl_host.read().is_some(), "the node published the storage host its drives are read through");

    let published = app.infra.objects.read().clone().expect("the node published its object layer");
    assert!(Arc::ptr_eq(&published, &objects), "install answers with the very object layer it published");
    assert!(crate::pools_ports::pool_administration(&*published).is_some(), "the published object layer is the pooled one, so the administration can downcast it");

    let listed = published.list_buckets(&ctx, BucketOptions::default()).await.expect("the published object layer answers a listing");
    assert_eq!(listed.iter().map(|bucket| bucket.name.as_str()).collect::<Vec<_>>(), [WRITABLE_BUCKET], "the buckets a client sees are the buckets of the pools that were published");
}
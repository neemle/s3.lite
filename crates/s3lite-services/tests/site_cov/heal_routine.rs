//! The routine that heals the site setup waits for the lease of the leader of the cluster: it ends when its context ends or
//! when nobody can grant a lease any more.
use s3lite_ctx::Ctx;
use s3lite_services::cmd::{SharedLock, install_site_replication, new_shared_lock_timeout};
use s3lite_testkit::site_pair::SiteNode;
use std::sync::Arc;
use std::time::Duration;

type Lease = Arc<tokio::sync::Mutex<tokio::sync::mpsc::Receiver<s3lite_types::reloc::locking::LockContext>>>;

/// A node whose leader lock nobody grants: the routine started on it waits for a lease.
async fn node_without_leader(tag: &str) -> (SiteNode, Lease) {
    let node = SiteNode::start(tag).await;
    let (sender, receiver) = tokio::sync::mpsc::channel(1);
    let lease: Lease = Arc::new(tokio::sync::Mutex::new(receiver));
    *node.server.app.infra.leader_lock.write() = Some(Arc::new(SharedLock { lock_context: sender, lock_context_rx: lease.clone(), timeout: new_shared_lock_timeout() }));
    // a system that did not start its routine yet
    install_site_replication(node.server.app);
    (node, lease)
}

/// Waits until the routine holds the receiver: it is waiting for a lease.
async fn routine_waits(lease: &Lease) {
    tokio::time::timeout(Duration::from_secs(20), async {
        while lease.try_lock().is_ok() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the routine waits for a lease");
}

/// Waits until the routine let go of the receiver: it ended.
async fn routine_ended(lease: &Lease) {
    let _released = tokio::time::timeout(Duration::from_secs(20), lease.lock()).await.expect("the routine ended and let the receiver go");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_heal_routine_that_waits_for_a_lease_ends_when_its_context_ends() {
    let (node, lease) = node_without_leader("heal-routine-ctx").await;
    let ctx = Ctx::background().child();
    let system = node.server.app.repl.site_replication_sys.clone().expect("the site replication system");
    system.initialize(&ctx, node.server.objects()).await.expect("the system starts without a saved setup");
    routine_waits(&lease).await;
    ctx.cancel();
    routine_ended(&lease).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_heal_routine_ends_when_the_leases_of_the_leader_lock_are_closed() {
    let (node, lease) = node_without_leader("heal-routine-gone").await;
    lease.lock().await.close();
    let (system, objects) = (node.server.app.repl.site_replication_sys.clone().expect("the site replication system"), node.server.objects());
    system.initialize(&Ctx::background(), objects).await.expect("the system starts without a saved setup");
    routine_ended(&lease).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(lease.lock().await.is_closed());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_saved_setup_without_peers_is_loaded_and_leaves_the_site_disabled() {
    let node = SiteNode::start("cov3-saved-without-peers").await;
    let meta = node.server.app.cells.rt.sys_dirs().meta().to_string();
    node.server.put_object(&meta, "config/site-replication/state.json", br#"{"version":1,"srState":{}}"#).await;
    let system = node.server.app.repl.site_replication_sys.clone().expect("the site replication system");
    tokio::time::timeout(Duration::from_secs(10), system.clone().initialize(&Ctx::background(), node.server.objects())).await.expect("the setup is read at once").expect("the setup is loaded");
    assert!(!system.is_enabled(), "a setup without peers is no setup");
}

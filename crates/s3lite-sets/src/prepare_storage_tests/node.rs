use crate::cmd::{AppState, FormatPool, ObjectLayerDeps, ObjectLayerDepsFromState};
use std::sync::Arc;
use std::time::Duration;
use s3lite_types::cmd::{EndpointCtx, EndpointServerPools, create_server_endpoints};
use s3lite_types::reloc::layout::PoolDisksLayout;
use std::sync::atomic::Ordering;
use crate::prepare_storage::prepare_storage_tests::dirs::Dirs;

/// A node state over the drives: the dependencies of its object layer and the endpoints of one pool.
pub(super) struct Node {
    pub(super) deps: Arc<ObjectLayerDeps>,
    pub(super) pools: EndpointServerPools,
}

impl Node {
pub(super) fn over(dirs: &Dirs) -> Node {
        let app: &'static AppState = Box::leak(Box::new(AppState::new()));
        app.cells.rt.is_cicd.store(true, Ordering::SeqCst);
        app.cells.rt.is_erasure.store(true, Ordering::SeqCst);
        let paths = dirs.strings();
        let layouts = vec![PoolDisksLayout { cmdline: paths.join(" "), layout: vec![paths.clone()] }];
        let (pools, _) = create_server_endpoints("127.0.0.1:9000", &layouts, false, &EndpointCtx::default()).expect("endpoints");
        *app.cells.rt.endpoints.write() = pools.clone();
        Node { deps: ObjectLayerDeps::from_state(app), pools }
    }

pub(super) fn pool(&self, first_disk: bool) -> FormatPool<'_> {
        let pool = &self.pools[0];
        FormatPool { first_disk, endpoints: &pool.endpoints, pool_count: 1, set_count: pool.set_count, set_drive_count: pool.drives_per_set, deployment_id: "" }
    }

/// The signal that ends a wait for the formats, sent after `millis`.
    pub(super) async fn stop_after(&self, millis: u64) {
        tokio::time::sleep(Duration::from_millis(millis)).await;
        self.deps.life.os_signal_ch.0.send(2).await.expect("the signal");
    }
}

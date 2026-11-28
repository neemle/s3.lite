use super::{LOCAL, PEER, test_system};
use crate::{
    NotificationHandle, ObjectLayer, ReplicationBacklog, ReplicationResync, ReplicationWorkers, ResyncOpts, admin_types,
};
use anyhow::Result;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use tokio::sync::mpsc;

struct LocalBacklog;

s3lite_service_core::impl_hub_any!(LocalBacklog);

#[async_trait::async_trait]
impl ReplicationBacklog for LocalBacklog {
    async fn get_mrf(&self, _: &Ctx, bucket: &str) -> mpsc::Receiver<admin_types::ReplicationMRF> {
        assert_eq!(bucket, "photos");
        let (sender, receiver) = mpsc::channel(1);
        sender
            .try_send(admin_types::ReplicationMRF {
                node_name: LOCAL.into(),
                bucket: bucket.into(),
                object: "local.jpg".into(),
                retry_count: 3,
                ..Default::default()
            })
            .unwrap();
        receiver
    }
}

#[async_trait::async_trait]
impl ReplicationResync for LocalBacklog {
    async fn start_resync(&self, _: &Ctx, _: Arc<dyn ObjectLayer>, _: ResyncOpts) -> Result<()> {
        panic!("reading the MRF does not start a resync")
    }

    async fn cancel_resync_id(&self, _: &str) {
        panic!("reading the MRF does not cancel a resync")
    }

    fn init_resync(&self, _: &Ctx, _: Vec<String>, _: Option<Arc<dyn ObjectLayer>>) -> Result<()> {
        panic!("reading the MRF does not start a resync")
    }

    async fn delete_resync_metadata(&self, _: &Ctx, _: &str) {
        panic!("reading the MRF does not edit replication state")
    }
}

impl ReplicationWorkers for LocalBacklog {
    fn resize_worker_priority(&self, _: &str, _: usize, _: usize) {
        panic!("reading the MRF does not change workers")
    }

    fn active_workers(&self) -> usize {
        panic!("reading the MRF needs no worker count")
    }
}

#[tokio::test]
async fn mrf_reports_include_the_local_backlog_when_it_is_selected() {
    let sys = test_system();
    let app = sys.deps.process;
    *app.cells.rt.local_node_name.write() = LOCAL.into();
    app.repl.replication_pool.set(Some(Arc::new(LocalBacklog)));
    let hub: &dyn NotificationHandle = &sys;
    let ctx = Ctx::background();

    let mut all = hub.get_replication_mrf(&ctx, "photos", "all").await;
    let mut counts = std::collections::HashMap::new();
    while let Some(record) = all.recv().await {
        counts.insert(record.node_name, record.retry_count);
    }
    assert_eq!(counts.len(), 2);
    assert_eq!(counts[LOCAL], 3);
    assert_eq!(counts[PEER], 2);

    let mut local = hub.get_replication_mrf(&ctx, "photos", LOCAL).await;
    assert_eq!(local.recv().await.unwrap().object, "local.jpg");
    assert!(local.recv().await.is_none());
}

use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::admin_types;
use crate::bucket_replication::resync_replication::send_mrf_reports;
use crate::bucket_replication::replication_pool::ReplicationPool;

impl ReplicationPool {
    /// getMRF returns MRF entries for this node.
    pub async fn get_mrf(&self, ctx: &Ctx, bucket: &str) -> Result<tokio::sync::mpsc::Receiver<admin_types::ReplicationMRF>> {
        let mrf_rec = self.load_mrf().await?;

        let (mrf_ch, mrf_rx) = tokio::sync::mpsc::channel::<admin_types::ReplicationMRF>(100);
        let ctx = ctx.clone();
        let bucket = bucket.to_string();
        let node_name = self.app.host_ports().node.local_node_name();
        tokio::spawn(send_mrf_reports(mrf_rec, (bucket, node_name), mrf_ch, ctx));

        Ok(mrf_rx)
    }
}

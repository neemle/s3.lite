use std::sync::Arc;
use crate::{BucketPrefix, FileInfo, ItemOrErr, ObjectInfo, WalkOptions, batch_listing_error};
use s3lite_ctx::Ctx;
use crate::pkg::env;
use crate::batch_handlers::replication_run::{Dispatch, ReplicationRun};
use crate::batch_handlers::constants::WALK_QUORUM_ENV;

/// Walks the source bucket of a push in this cluster and hands the objects that pass the filter to the workers.
#[derive(Clone)]
pub(crate) struct SourceWalk {
    pub(super) run: Arc<ReplicationRun>,
    pub(super) ctx: Ctx,
}

impl SourceWalk {
pub fn new(run: &Arc<ReplicationRun>, ctx: &Ctx) -> Self {
        SourceWalk { run: run.clone(), ctx: ctx.clone() }
    }

pub(crate) async fn feed(&self, dispatch: &mut Dispatch) {
        let (sender, mut receiver) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(100);
        tokio::spawn(self.clone().walk_prefixes(sender));
        while let Some(item) = receiver.recv().await {
            if self.ctx.cause_err().is_some() {
                // Refused or canceled: schedule nothing more.
                continue;
            }
            if let Some(error) = item.err {
                self.run.log(&self.ctx, Some(&error), "res.Err");
                dispatch.fail_listing(error);
                continue;
            }
            dispatch.submit(item.item.delete_marker, item.item).await;
        }
    }

async fn walk_prefixes(self, sender: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>) {
        let bucket = &self.run.replication.source.bucket;
        for prefix in self.run.replication.listing_prefixes() {
            let (prefix_sender, mut prefix_walked) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(100);
            if let Err(error) = self.run.api.walk(&self.ctx, BucketPrefix::new(bucket, &prefix), prefix_sender, self.walk_options()).await {
                self.ctx.cancel_with_cause(batch_listing_error(error));
                return;
            }
            while let Some(object) = prefix_walked.recv().await {
                let _ = sender.send(object).await;
            }
        }
    }

fn walk_options(&self) -> WalkOptions {
        let quorum = env::get_value(WALK_QUORUM_ENV, "strict");
        let (filter, involves_s3) = (self.run.filter.clone(), self.run.replication.involves_s3());
        WalkOptions { filter: Some(Arc::new(move |info: FileInfo| filter.selects_for_push(&info, involves_s3))), ask_disks: quorum, ..Default::default() }
    }
}

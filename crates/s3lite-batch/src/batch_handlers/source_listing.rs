use crate::prelude::{Error, Result};
use std::sync::Arc;
use crate::{
    batch_job_replicate_resource_remote, BatchJobAuthzError, ObjectInfo, batch_log_if,
    http_status, is_err_method_not_allowed, is_err_object_not_found, object_err_view,
};
use crate::s3_client as s3c;
use s3lite_ctx::Ctx;
use crate::batch_handlers::replication_run::{Dispatch, ReplicationRun};
use crate::batch_handlers::batch_object::to_object_info;

/// Lists the bucket of the remote source of a pull and hands the objects that pass the filter to the workers.
#[derive(Clone)]
pub(crate) struct SourceListing {
    pub(super) run: Arc<ReplicationRun>,
    pub(super) ctx: Ctx,
}

impl SourceListing {
pub fn new(run: &Arc<ReplicationRun>, ctx: &Ctx) -> Self {
        SourceListing { run: run.clone(), ctx: ctx.clone() }
    }

pub(crate) async fn feed(&self, dispatch: &mut Dispatch) {
        let mut listing = self.list();
        while let Some(listed) = listing.recv().await {
            let is_delete_marker = listed.is_delete_marker;
            if let Some(object) = self.admit(dispatch, listed).await {
                dispatch.submit(is_delete_marker, object).await;
            }
        }
    }

fn list(&self) -> tokio::sync::mpsc::Receiver<s3c::ObjectInfo> {
        let (sender, receiver) = tokio::sync::mpsc::channel::<s3c::ObjectInfo>(1);
        tokio::spawn(self.clone().list_prefixes(sender));
        receiver
    }

async fn list_prefixes(self, sender: tokio::sync::mpsc::Sender<s3c::ObjectInfo>) {
        for prefix in self.run.replication.listing_prefixes() {
            self.forward_prefix(prefix, &sender).await;
        }
    }

// Forwards the objects under the prefix. The feed reads the listing to its end, so the receiver is there until then.
    async fn forward_prefix(&self, prefix: String, sender: &tokio::sync::mpsc::Sender<s3c::ObjectInfo>) {
        let source = &self.run.replication.source;
        let options = s3c::ListObjectsOptions { prefix, with_versions: source.type_ == batch_job_replicate_resource_remote(), recursive: true, with_metadata: true };
        let mut listed = self.run.core.client.list_objects(&self.ctx, &source.bucket, options);
        while let Some(object) = listed.recv().await {
            let _ = sender.send(object).await;
        }
    }

/// The object to replicate for a listed one, or `None` when it is left out or the attempt does not take more.
    async fn admit(&self, dispatch: &Dispatch, listed: s3c::ObjectInfo) -> Option<ObjectInfo> {
        if self.ctx.cause_err().is_some() {
            // Refused or canceled: schedule nothing more.
            return None;
        }
        if let Some(error) = listed.err {
            Self::fail_listing(dispatch, error);
            return None;
        }
        let object = self.describe(&listed).await?;
        self.run.filter.selects_for_pull(&object).then_some(object)
    }

pub(super) fn fail_listing(dispatch: &Dispatch, error: Error) {
        let status = s3c::to_error_response(&error).status_code;
        if status == http_status(::http::StatusCode::UNAUTHORIZED) || status == http_status(::http::StatusCode::FORBIDDEN) {
            dispatch.stop(BatchJobAuthzError { reason: format!("source listing denied: {error}") }.into());
        } else {
            dispatch.fail_listing(error);
        }
    }

/// The object as the filter needs it. A listing of an S3 service does not report all user metadata and the tags, so
    /// they are read per object when the filter looks at them; `None` when that fails.
    async fn describe(&self, listed: &s3c::ObjectInfo) -> Option<ObjectInfo> {
        let source = &self.run.replication.source;
        let filter = &self.run.filter;
        let client = &self.run.core.client;
        let mut object = to_object_info(&source.bucket, &listed.key, listed.clone());
        if source.type_ == batch_job_replicate_resource_remote() {
            return Some(object);
        }
        if filter.has_metadata() && !filter.only_storage_class() {
            let stat = client.stat_object(&self.ctx, &source.bucket, &listed.key, s3c::StatObjectOptions::default()).await;
            object = to_object_info(&source.bucket, &listed.key, self.unless_gone(stat, &listed.key)?);
        }
        if filter.has_tags() {
            let tags = client.get_object_tagging(&self.ctx, &source.bucket, &listed.key, s3c::GetObjectTaggingOptions::default()).await;
            object.user_tags = self.unless_gone(tags, &listed.key)?.string();
        }
        Some(object)
    }

/// The value of a read of the source, or `None`; a failure is logged unless the object is gone or readable by listing only.
    fn unless_gone<T>(&self, read: Result<T>, key: &str) -> Option<T> {
        match read {
            Ok(value) => Some(value),
            Err(error) => {
                let view = object_err_view(&error, &[&self.run.replication.source.bucket, key]);
                if !is_err_method_not_allowed(&view) && !is_err_object_not_found(&view) {
                    batch_log_if(&self.ctx, Some(&error), &[]);
                }
                None
            }
        }
    }
}

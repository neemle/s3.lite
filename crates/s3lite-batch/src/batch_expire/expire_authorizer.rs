use crate::prelude::{Error, Result};
use std::sync::Arc;
use crate::{
    BatchJobPrincipal, EvalRetentionBypassFn, ObjectInfo, ObjectLocked,
    enforce_retention_for_deletion, is_err_method_not_allowed,
};
use s3lite_ctx::Ctx;
use crate::chain::continue_with;
use futures::future::BoxFuture;
use crate::batch_expire::batch_job_expire::BatchJobExpire;

/// The authorization of the deletes of one key for the submitter of a job: each version a delete removes needs the
/// actions of expiring it (`BatchJobExpire::expire_authz_requests`).
pub(super) struct ExpireAuthorizer {
    pub(super) expire: Arc<BatchJobExpire>,
    pub(super) principal: BatchJobPrincipal,
    pub(super) ctx: Ctx,
    pub(super) name: String,
}

impl ExpireAuthorizer {
// The checks of the delete of one version, under the object's write lock, with the version as it is then (`read`,
    // or the error of reading it). A version that Object Lock protects is left (ObjectLocked) and one that the submitter
    // may not delete is refused (batchJobAuthzError). An unreadable version is not deleted.
    async fn check_delete(&self, version_id: &str, read: ObjectInfo, read_error: Option<Error>) -> Result<()> {
        continue_with(Self::readable(&read, read_error), |()| async move {
            if enforce_retention_for_deletion(&self.ctx, &read) {
                return Err(ObjectLocked { bucket: self.expire.bucket.clone(), object: self.name.clone(), version_id: version_id.to_string(), ..Default::default() }.into());
            }
            self.authorize_version(version_id, &read.user_tags).await
        })
        .await
    }

/// Whether the version can be taken as read: a delete marker reads as MethodNotAllowed; any other error, including a missing
    /// version, stops the delete.
    fn readable(read: &ObjectInfo, read_error: Option<Error>) -> Result<()> {
        let marker = read_error.as_ref().is_some_and(is_err_method_not_allowed) && (read.delete_marker || !read.version_purge_status.empty());
        match read_error {
            Some(read_error) if !marker => Err(read_error),
            _ => Ok(()),
        }
    }

async fn authorize_version(&self, version_id: &str, user_tags: &str) -> Result<()> {
        for request in self.expire.expire_authz_requests(&self.name, version_id, user_tags) {
            self.principal.authorize(request).await?;
        }
        Ok(())
    }

async fn authorize_purge(&self, versions: Vec<ObjectInfo>) -> Result<()> {
        for version in &versions {
            self.authorize_version(&version.version_id, &version.user_tags).await?;
        }
        Ok(())
    }

/// The delete check of the version `version_id`, to hand to the object layer.
    pub(super) fn into_delete_check(self, version_id: String) -> EvalRetentionBypassFn {
        let authorizer = Arc::new(self);
        Arc::new(move |read: ObjectInfo, read_error: Option<Error>| -> BoxFuture<'static, Result<()>> {
            let (authorizer, version_id) = (authorizer.clone(), version_id.clone());
            Box::pin(async move { authorizer.check_delete(&version_id, read, read_error).await })
        })
    }

/// The authorization of a purge of all versions of the key: each version the purge would delete, as it holds it.
    pub(super) fn into_purge_check(self) -> Arc<dyn Fn(Vec<ObjectInfo>) -> BoxFuture<'static, Result<()>> + Send + Sync> {
        let authorizer = Arc::new(self);
        Arc::new(move |versions: Vec<ObjectInfo>| {
            let authorizer = authorizer.clone();
            Box::pin(async move { authorizer.authorize_purge(versions).await })
        })
    }
}

#[cfg(test)]
#[path = "expire_authorizer_tests.rs"]
mod expire_authorizer_tests;

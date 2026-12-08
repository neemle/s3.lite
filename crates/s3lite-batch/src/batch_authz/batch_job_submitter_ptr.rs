use crate::prelude::Result;
use std::sync::Arc;
use crate::{AuthCtx, BatchJobPrincipal};
use s3lite_ctx::Ctx;
use crate::batch_authz::batch_job_submitter::BatchJobSubmitter;
use crate::batch_authz::submitter_resolution::SubmitterResolution;
use crate::batch_authz::batch_authz_request::BatchAuthzRequest;

// The reference methods with a pointer receiver that may be nil
// (`(*batchJobSubmitter)(nil).principal`) are implemented on Option<batchJobSubmitter>.
pub trait BatchJobSubmitterPtr {
    fn principal(&self, auth: AuthCtx<'static>, ctx: &Ctx) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<BatchJobPrincipal>> + Send + '_>>;
    fn authorize<'a>(&'a self, auth: AuthCtx<'static>, ctx: &'a Ctx, reqs: &'a [BatchAuthzRequest]) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send + 'a>>;
}

impl BatchJobSubmitterPtr for Option<BatchJobSubmitter> {
    // principal resolves the binding against current IAM state. It fails if the
    // credential no longer exists, is no longer valid, or is no longer the one
    // that was bound.
    fn principal(&self, auth: AuthCtx<'static>, ctx: &Ctx) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<BatchJobPrincipal>> + Send + '_>> {
        let ctx = ctx.clone();
        Box::pin(async move {
            let submitter = match self {
                Some(submitter) if !submitter.access_key.is_empty() => submitter,
                _ => return Err(SubmitterResolution::resubmit()),
            };
            let root = auth.iam.active_cred.read().clone();
            SubmitterResolution { auth, ctx, submitter, root }.resolve().await
        })
    }

    // authorize resolves the submitter and evaluates each request.
    fn authorize<'a>(&'a self, auth: AuthCtx<'static>, ctx: &'a Ctx, reqs: &'a [BatchAuthzRequest]) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send + 'a>> {
        Box::pin(async move {
            let resolved = self.principal(auth, ctx).await?;
            for request in reqs.iter() {
                resolved.authorize(request.clone()).await?;
            }
            Ok(())
        })
    }
}

impl BatchJobSubmitterPtr for Arc<BatchJobSubmitter> {
    fn principal(&self, auth: AuthCtx<'static>, ctx: &Ctx) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<BatchJobPrincipal>> + Send + '_>> {
        (**self).principal(auth, ctx)
    }
    fn authorize<'a>(&'a self, auth: AuthCtx<'static>, ctx: &'a Ctx, reqs: &'a [BatchAuthzRequest]) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send + 'a>> {
        (**self).authorize(auth, ctx, reqs)
    }
}

impl BatchJobSubmitterPtr for Option<Arc<BatchJobSubmitter>> {
    fn principal(&self, auth: AuthCtx<'static>, ctx: &Ctx) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<BatchJobPrincipal>> + Send + '_>> {
        let ctx = ctx.clone();
        let held: Option<BatchJobSubmitter> = self.as_ref().map(|shared| (**shared).clone());
        Box::pin(async move { held.principal(auth, &ctx).await })
    }
    fn authorize<'a>(&'a self, auth: AuthCtx<'static>, ctx: &'a Ctx, reqs: &'a [BatchAuthzRequest]) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send + 'a>> {
        let held: Option<BatchJobSubmitter> = self.as_ref().map(|shared| (**shared).clone());
        Box::pin(async move { held.authorize(auth, ctx, reqs).await })
    }
}

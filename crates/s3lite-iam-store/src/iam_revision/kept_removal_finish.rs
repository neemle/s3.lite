// Finishes, outside of any change of the record, the removal that is already kept for it.
use crate::iam_revision::revision_write::RevisionWrite;
use crate::{AuthCtx, IAMStorageAPI, IamRevision};
use anyhow::Result;
use s3lite_ctx::Ctx;

pub async fn finish_iam_removal(auth: &AuthCtx<'_>, ctx: &Ctx, store: &dyn IAMStorageAPI, path: &str) -> Result<()> {
    let previous = IamRevision::default();
    let mut write = RevisionWrite { auth, store, ctx: ctx.clone(), path, opts: Vec::new(), previous, retained: false };
    // under the lock of the record: no other node writes it meanwhile
    let _lock_guard = write.lock_revision().await?;
    write.finish_removal().await
}

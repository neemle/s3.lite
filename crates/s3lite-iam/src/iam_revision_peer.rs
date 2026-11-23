//! The IAM revision protocol of a peer's call (the site replication RPC `IamRevisions`).
#![warn(unused_must_use)]
use crate::iam_replication_protocol::{IAMStoreSysIamReplicationProtocol1, apply_iam_replication_item};
use crate::iam_sys::IamStoreSlots;
use s3lite_service_core::cmd::{AppState, AuthCtx, batch, invalid_request};
use s3lite_service_core::cmd::iam_types::{IAM_REVISION_PROTOCOL, IamRevisionBatch, MAX_IAM_REVISION_BATCH};
use s3lite_service_core::cmd::site_replication_types::err_sr_invalid_request;
use base64::Engine as _;
use crate::ReaderPtr as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use crate::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use anyhow::anyhow;
use s3lite_service_core::prelude::Result;
use s3lite_ctx::Ctx;
use s3lite_sitepb::pb;

/// The IAM revision protocol of a peer's call: applies the batch (a JSON `iamRevisionBatch`, none for a status request) and
/// answers with the status of this site's IAM revisions and the failures of the items.
pub async fn peer_iam_revisions_of(app: &'static AppState, ctx: &Ctx, batch_json: &[u8]) -> Result<pb::IamRevisionsReply> {
    let mut failures: Vec<String> = Vec::new();
    if !batch_json.is_empty() {
        let batch: IamRevisionBatch = serde_json::from_slice(batch_json).map_err(err_sr_invalid_request)?;
        if batch.version != IAM_REVISION_PROTOCOL || batch.items.is_empty() || batch.items.len() > MAX_IAM_REVISION_BATCH {
            return Err(invalid_request());
        }
        for (i, item) in batch.items.into_iter().enumerate() {
            let ty = item.type_.clone();
            if let Err(error) = apply_iam_replication_item(&AuthCtx::of(app), ctx, item).await {
                failures.push(format!("item {i} ({ty}): {error}"));
            }
        }
    }
    let store = app.iam.try_store().ok_or_else(|| anyhow!("IAM is not initialized"))?;
    let status = store.iam_revision_status();
    Ok(pb::IamRevisionsReply { version: status.version, node: status.node, instance: status.instance, digest: status.digest, errors: failures })
}

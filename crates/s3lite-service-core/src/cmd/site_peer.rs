//! What a site does when a peer calls it (the server side of the site-to-site RPC): dispatch of the replicated IAM items,
//! bucket metadata and bucket operations to the site replication system, the IAM revision protocol, and the check of the
//! account a call is made as.
use super::*;
use crate::admin_types;
use crate::pkg::policy;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_sitepb::pb;

pub fn invalid_request() -> Error {
    err_sr_invalid_request(anyhow::Error::new(RequestError::InvalidArgument))
}

/// The secret key of the account `access_key` when the account is valid and its policy allows the admin action `action`
/// (what the admin API checks after the signature of a request); None otherwise.
pub(crate) async fn site_caller_secret(app: &'static AppState, access_key: &str, action: policy::AdminAction) -> Option<String> {
    let auth = AuthCtx::of(app);
    let head = ReqHead::new(&::http::Method::POST, &::http::Uri::from_static("/"), &::http::HeaderMap::new(), "", false);
    let (credentials, owner, error) = crate::cmd::check_key_valid(&auth, &Ctx::background(), "", access_key).await;
    if error != ERR_NONE {
        return None;
    }
    let allowed = auth
        .iam
        .iam_sys
        .is_allowed(policy::Args {
            account_name: credentials.access_key.clone(),
            groups: credentials.groups.clone(),
            action: policy::Action::from(action),
            condition_values: get_condition_values(auth.iam, &head, "", &credentials),
            is_owner: owner,
            claims: credentials.claims.clone(),
            ..Default::default()
        })
        .await;
    allowed.then_some(credentials.secret_key)
}

/// The IAM revision protocol of a peer's call: applies the batch (a JSON `iamRevisionBatch`, none for a status request) and
/// answers with the status of this site's IAM revisions and the failures of the items.
pub async fn peer_iam_revisions(app: &'static AppState, ctx: &Ctx, batch_json: &[u8]) -> Result<pb::IamRevisionsReply> {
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
    let store = app.iam.iam_sys.read().as_ref().map(|sys| sys.store()).ok_or_else(|| anyhow!("IAM is not initialized"))?;
    let status = store.iam_revision_status();
    Ok(pb::IamRevisionsReply { version: status.version, node: status.node, instance: status.instance, digest: status.digest, errors: failures })
}



use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use crate::internal::auth;
use s3lite_ctx::Ctx;
use crate::internal::logger::reqinfo::req_field::ReqField;
use crate::internal::logger::reqinfo::req_info_2::ReqInfo;
use crate::internal::logger::reqinfo::request_origin::RequestOrigin;

fn req_field_is_empty(f: &ReqField<String>) -> bool {
    f.0.read().is_empty()
}

// NewReqInfo :
pub fn new_req_info(origin: &RequestOrigin<'_>, bucket: &str, object: &str) -> ReqInfo {
    ReqInfo {
        remote_host: origin.remote_host.to_string(),
        user_agent: origin.user_agent.to_string(),
        api: origin.api.to_string(),
        deployment_id: origin.deployment_id.to_string(),
        request_id: origin.request_id.to_string(),
        bucket_name: bucket.to_string().into(),
        object_name: object.to_string().into(),
        ..Default::default()
    }
}

// SetReqInfo sets ReqInfo in the context.
pub fn set_req_info(ctx: &Ctx, request: impl Into<Arc<ReqInfo>>) -> Ctx {
    let request: Arc<ReqInfo> = request.into();
    ctx.with_value(request)
}

// The ReqInfo of the context; a context without one carries an empty value (the entry then logs as `SYSTEM`).
pub fn request_info(ctx: &Ctx) -> Arc<ReqInfo> {
    ctx.value::<Arc<ReqInfo>>().unwrap_or_default()
}

// GetReqInfo returns the ReqInfo of the context: always `Some` (Go's nil check stays valid for the callers).
pub fn get_req_info(ctx: &Ctx) -> Option<Arc<ReqInfo>> {
    Some(request_info(ctx))
}

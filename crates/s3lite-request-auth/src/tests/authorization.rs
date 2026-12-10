use crate::auth_handler::{
    PutCaller, authorize_bucket_request_with, authorize_head_with, authorize_replication_delete_with,
    delete_object_action, get_claims_from_token_with, is_put_action_allowed_caller_with,
    must_get_claims_from_head_with, proxy_head_by_node_index, proxy_head_by_token,
};
use crate::cmd::{AppState, AuthCtx, BucketPolicyQueries, ProxyCtx, ReqHead, TagCtx, get_key_separator};
use crate::install_request_auth;
use crate::internal::logger::{ReqInfo, request_info, set_req_info};
use crate::jwt::authenticate_node;
use crate::lowered::{HeadAuthorization, authorize_request_with_existing_tags_with};
use ::http::{HeaderMap, Method, Uri};
use bytes::Bytes;
use s3lite_auth::auth;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::roundtrip::{HttpRequest, HttpResponse, ReqBody, RoundTripper};
use s3lite_policy::domain::policy;
use s3lite_types::cmd::{Endpoint, ProxyEndpoint};
use s3lite_types::reloc::api_errors::{ERR_ACCESS_DENIED, ERR_NONE};
use std::sync::Arc;

mod authorization_checks;
mod authorization_metrics_and_routing;
use authorization_checks::{head};

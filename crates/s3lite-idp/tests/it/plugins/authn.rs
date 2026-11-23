use s3lite_idp::internal::config::identity::plugin as authn;
use s3lite_idp::internal::config::policy::plugin as authz;
use s3lite_time::Timestamp;
use crate::common::{cfg, clean, client, env_with};
use crate::http::{HttpServer, Resp};
use s3lite_config::internal::config;
use s3lite_idp::internal::config::identity::tls;
use s3lite_idp::internal::config::policy::opa;
use s3lite_kernel::domain::kernel::arn;
use s3lite_policy::domain::policy;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

pub(super) struct Authn {
    pub(super) srv: HttpServer,
    pub(super) plugin: Arc<authn::AuthNPlugin>,
    pub(super) arn: arn::ARN,
    pub(super) stop: CancellationToken,
}

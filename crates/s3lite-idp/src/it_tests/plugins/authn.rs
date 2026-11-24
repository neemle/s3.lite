use crate::internal::config::identity::plugin as authn;
use crate::it_tests::http::HttpServer;
use s3lite_kernel::domain::kernel::arn;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

pub(super) struct Authn {
    pub(super) srv: HttpServer,
    pub(super) plugin: Arc<authn::AuthNPlugin>,
    pub(super) arn: arn::ARN,
    pub(super) stop: CancellationToken,
}

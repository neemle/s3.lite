use crate::internal::grid::*;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use tokio::sync::mpsc;
use crate::handlers_tests::text::Text;

pub(super) type NamedRoundsServe = Arc<dyn Fn(Ctx, MSS, mpsc::Sender<Text>) -> futures::future::BoxFuture<'static, Option<RemoteErr>> + Send + Sync>;

use crate::internal::grid::*;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use tokio::sync::mpsc;
use crate::handlers_tests::text::Text;

pub(super) type RoundsServe = Arc<dyn Fn(Ctx, NoPayload, mpsc::Sender<Text>) -> futures::future::BoxFuture<'static, Option<RemoteErr>> + Send + Sync>;

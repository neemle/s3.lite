use s3lite_grid::internal::grid::*;
use s3lite_msgp as msgp;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use crate::text::Text;

pub(super) type RoundsServe = Arc<dyn Fn(Ctx, NoPayload, mpsc::Sender<Text>) -> futures::future::BoxFuture<'static, Option<RemoteErr>> + Send + Sync>;

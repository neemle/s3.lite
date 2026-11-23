use crate::prelude::Error;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

// logger = func(ctx context.Context, err error, id string, errKind ...any)
pub(crate) type LogOnceFn = Arc<dyn Fn(CancellationToken, &Error, &str) + Send + Sync>;

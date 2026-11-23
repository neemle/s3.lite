use crate::env::*;
use s3lite_services::prelude::*;
use crate::object_pool::fixture::{PoolShape, TestServer};
use s3lite_ctx::{Ctx, CtxError};

pub(super) type Acquired = Result<(LockContext, Box<dyn FnOnce() + Send>)>;

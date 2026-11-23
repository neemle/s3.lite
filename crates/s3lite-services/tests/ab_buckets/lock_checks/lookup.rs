use crate::common::*;
use crate::prelude::*;
use s3lite_services::internal::bucket::object::lock as objectlock;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_services::internal::auth;
use s3lite_services::pkg::policy;
use s3lite_testkit::services_server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;

pub(super) type Lookup = dyn Fn() -> Result<ObjectInfo> + Send + Sync;

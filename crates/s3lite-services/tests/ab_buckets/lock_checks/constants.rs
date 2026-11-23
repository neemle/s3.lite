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

pub(super) const FUTURE: &str = "2999-01-01T00:00:00Z";

pub(super) const PAST: &str = "2001-01-01T00:00:00Z";

pub(super) const VERSION: &str = "7b2fd3d0-8a5c-4a3d-a1de-6f7a2d4c9e11";

pub(super) const RETENTION: [(&str, &str); 2] = [("x-amz-object-lock-mode", "GOVERNANCE"), ("x-amz-object-lock-retain-until-date", FUTURE)];

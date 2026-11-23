use crate::prelude::*;
use s3lite_services::internal::bucket::object::lock as objectlock;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub(super) const PAST: &str = "2001-01-01T00:00:00Z";

pub(super) const FUTURE: &str = "2999-01-01T00:00:00Z";

pub(super) const LATER_FUTURE: &str = "2999-06-01T00:00:00Z";

pub(super) const STAMP_OLD: &str = "2020-01-01T00:00:00Z";

pub(super) const STAMP_NEW: &str = "2021-01-01T00:00:00Z";

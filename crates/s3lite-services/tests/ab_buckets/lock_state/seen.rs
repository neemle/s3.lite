use crate::prelude::*;
use s3lite_services::internal::bucket::object::lock as objectlock;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub(super) type Seen = Arc<Mutex<Vec<(String, String, String, bool)>>>;

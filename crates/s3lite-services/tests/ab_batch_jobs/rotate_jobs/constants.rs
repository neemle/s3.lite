use crate::common::*;
use crate::prelude::*;
use s3lite_services::internal::crypto::Type as _;
use crate::start_authorized::info_of;
use s3lite_ctx::Ctx;
use s3lite_services::internal::{crypto, kms};
use s3lite_services::pkg::policy;
use s3lite_testkit::services_server::TestServer;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

pub(super) const KEY_ID: &str = "key-1";

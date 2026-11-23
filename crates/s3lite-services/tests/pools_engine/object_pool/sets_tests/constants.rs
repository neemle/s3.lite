use crate::env::*;
use s3lite_services::prelude::*;
use crate::object_pool::fixture::{PoolShape, TestServer, put_reader};
use s3lite_services::admin_types;
use s3lite_ctx::Ctx;
use std::path::PathBuf;

pub(super) const BUCKET: &str = "sets-bucket";

pub(super) const V1: &str = "11111111-1111-4111-8111-111111111111";

pub(super) const V2: &str = "22222222-2222-4222-8222-222222222222";

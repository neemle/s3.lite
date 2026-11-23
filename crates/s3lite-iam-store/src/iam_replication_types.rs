use super::*;
use crate::prelude::*;
use std::sync::LazyLock;
use crate::admin_types;
use s3lite_ctx::Ctx;

pub const IAM_STS_DELETE_TYPE: &str = "silo-sts-revocation";

pub const IAM_USER_BOUNDARY_TYPE: &str = "silo-user-revocation";

pub const IAM_GROUP_BOUNDARY_TYPE: &str = "silo-group-revocation";

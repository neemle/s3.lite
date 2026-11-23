use crate::cmd::*;
use crate::prelude::*;
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult};
use crate::pkg::{env, policy};
use axum::response::Response;

pub(super) type PoolsResult<'a> = std::result::Result<&'a dyn PoolAdministrationHandle, AdminErr>;

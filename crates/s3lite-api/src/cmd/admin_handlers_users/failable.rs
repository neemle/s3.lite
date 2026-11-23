use crate::cmd::*;
use crate::prelude::*;
use crate::pkg::ldap as xldap;
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult, ZipBuf, parent_or_self};
use crate::admin_types;
use crate::pkg::policy;
use s3lite_time::Timestamp;
use crate::internal::{auth, logger};
use s3lite_ctx::Ctx;
use crate::internal::config::dns;

pub(super) type Failable<T> = std::result::Result<T, AdminErr>;

pub(super) type Failable<T> = std::result::Result<T, AdminErr>;

pub(super) type Failable<T> = std::result::Result<T, AdminErr>;

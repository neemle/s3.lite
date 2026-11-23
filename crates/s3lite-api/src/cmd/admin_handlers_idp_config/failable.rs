use crate::cmd::*;
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult};
use crate::internal::config;
use crate::admin_types;
use crate::pkg::{ldap, policy};
use crate::s3_client::pkg::set;

pub(super) type Failable<T> = std::result::Result<T, AdminErr>;

pub(super) type Failable<T> = std::result::Result<T, AdminErr>;

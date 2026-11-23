use crate::cmd::*;
use crate::prelude::*;
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult, parent_or_self};
use crate::internal::auth;
use crate::admin_types;
use crate::pkg::policy;

pub(super) type Failable<T> = std::result::Result<T, AdminErr>;

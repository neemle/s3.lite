//! The log calls of the subsystems: each one takes an error of any shape, and the calls of the IAM and of the peers leave out the
//! error of a connection that is gone.
use crate::cmd::*;
use crate::internal::grid;
use s3lite_ctx::Ctx;

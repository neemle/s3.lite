//! The credentials behind an access key, as every authentication reads them: the account (root or IAM, temporary, service
//! account), the checks of its session token and claims, and whether it is the owner.
use super::super::*;
use crate::prelude::*;
use crate::cmd::Verdict;
use s3lite_auth::auth;
use s3lite_policy::domain::policy;
use s3lite_ctx::Ctx;
use subtle::ConstantTimeEq;







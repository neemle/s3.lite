use crate::prelude::*;
use crate::support::{ObjectScope, request_ctx, request_head};
use s3lite_ctx::Ctx;
use s3lite_services::internal::auth;
use s3lite_services::pkg::policy;
use s3lite_testkit::services_server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};

pub(super) trait Tap: Sized {
    fn tap(self, check: impl FnOnce(&Self)) -> Self {
        check(&self);
        self
    }
}

impl Tap for auth::Credentials {}

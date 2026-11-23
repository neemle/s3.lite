use crate::common::*;
use crate::prelude::*;
use s3lite_services::internal::bucket::object::lock as objectlock;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_services::internal::auth;
use s3lite_services::pkg::policy;
use s3lite_testkit::services_server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;
use crate::lock_checks::locked_retention::{head, not_found};

pub(super) struct Case<'a> {
    pub(super) server: &'a TestServer,
    pub(super) head: ReqHead,
    pub(super) stored: GetObjectInfoFn,
    pub(super) retention_perm: APIErrorCode,
    pub(super) hold_perm: APIErrorCode,
    pub(super) object: &'a str,
    pub(super) trusted: bool,
}

impl<'a> Case<'a> {
pub(super) fn new(server: &'a TestServer, head: ReqHead) -> Self {
        Case { server, head, stored: not_found(), retention_perm: ERR_NONE, hold_perm: ERR_NONE, object: "obj", trusted: false }
    }

pub(super) async fn run(&self) -> std::result::Result<PutObjectLock, APIErrorCode> {
        let ctx = Ctx::background();
        PutLockCheck {
            buckets: &self.server.app.buckets,
            ctx: &ctx,
            request_head: &self.head,
            bucket: BUCKET,
            object: self.object,
            get_object_info_fn: &self.stored,
            retention_perm_err: self.retention_perm,
            legal_hold_perm_err: self.hold_perm,
            replica_trusted: self.trusted,
        }
        .run()
        .await
    }
}

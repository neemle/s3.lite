use crate::cmd::*;
use crate::internal::logger::target::loggertypes as types;
use s3lite_testkit::ldap_server::fake::Server as LdapServer;
use s3lite_urlkit as url;
use crate::cmd::tests::admin_support::mark_healing;
use crate::cmd::tests::server::TestServer;
use crate::admin_types;
use crate::internal::event::{EventTarget, TargetID};
use crate::internal::{kms, logger};
use crate::internal::logger::LogSink;
use s3lite_ctx::Ctx;
use s3lite_testkit::http_server::{HttpServer, Resp};
use s3lite_testkit::ldap_server::standard_directory;
use s3lite_testkit::ldap_server::standard_directory::{GROUPS, PEOPLE, SVC_DN, SVC_PW};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use crate::cmd::tests::info_edges::health_are::endpoint;

/// A log target that answers or not.
pub(super) struct Sink {
    pub(super) name: &'static str,
    pub(super) endpoint: &'static str,
    pub(super) online: bool,
}

#[async_trait::async_trait]
impl LogSink for Sink {
    fn string(&self) -> String {
        self.name.to_string()
    }

    fn endpoint(&self) -> String {
        self.endpoint.to_string()
    }

    fn stats(&self) -> types::TargetStats {
        types::TargetStats::default()
    }

    async fn initialize(&self, _ctx: &Ctx) -> anyhow::Result<()> {
        Ok(())
    }

    fn is_online(&self, _ctx: &Ctx) -> bool {
        self.online
    }

    fn cancel(&self) {}

    fn deliver_entry(&self, _ctx: &Ctx, _entry: &dyn std::any::Any) -> anyhow::Result<()> {
        Ok(())
    }

    fn type_(&self) -> types::TargetType {
        types::TARGET_HTTP
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

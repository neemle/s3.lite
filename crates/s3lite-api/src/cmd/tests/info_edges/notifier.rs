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

/// An event target that is active, not active or cannot say.
pub(super) struct Notifier {
    pub(super) id: &'static str,
    pub(super) active: Option<bool>,
}

impl EventTarget for Notifier {
    fn id(&self) -> TargetID {
        TargetID { id: self.id.to_string(), name: "webhook".to_string() }
    }

    fn is_active(&self) -> anyhow::Result<bool> {
        self.active.ok_or_else(|| anyhow::anyhow!("unreachable"))
    }

    fn save(&self, _event: crate::internal::event::Event) -> anyhow::Result<()> {
        Ok(())
    }

    fn send_from_store(&self, _key: crate::internal::store::Key) -> anyhow::Result<()> {
        Ok(())
    }

    fn close(&self) -> anyhow::Result<()> {
        Ok(())
    }

    fn store(&self) -> Option<&dyn crate::internal::store::Store<crate::internal::event::Event>> {
        None
    }
}

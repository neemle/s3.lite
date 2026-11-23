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

/// A KMS that does not answer.
pub(super) struct DownKms;

#[async_trait::async_trait]
impl kms::Conn for DownKms {
    async fn version(&self) -> anyhow::Result<String> {
        Err(anyhow::anyhow!("down"))
    }

    async fn ap_is(&self) -> anyhow::Result<Vec<admin_types::KMSAPI>> {
        Err(anyhow::anyhow!("down"))
    }

    async fn status(&self) -> anyhow::Result<std::collections::HashMap<String, admin_types::ItemState>> {
        Err(anyhow::anyhow!("down"))
    }

    async fn create_key(&self, _request: &kms::CreateKeyRequest) -> anyhow::Result<()> {
        Err(anyhow::anyhow!("down"))
    }

    async fn list_keys(&self, _request: &kms::ListRequest) -> anyhow::Result<(Vec<admin_types::KMSKeyInfo>, String)> {
        Err(anyhow::anyhow!("down"))
    }

    async fn generate_key(&self, _request: &kms::GenerateKeyRequest) -> anyhow::Result<kms::DEK> {
        Err(anyhow::anyhow!("down"))
    }

    async fn decrypt(&self, _request: &kms::DecryptRequest) -> anyhow::Result<Vec<u8>> {
        Err(anyhow::anyhow!("down"))
    }

    async fn mac(&self, _request: &kms::MACRequest) -> anyhow::Result<Vec<u8>> {
        Err(anyhow::anyhow!("down"))
    }
}

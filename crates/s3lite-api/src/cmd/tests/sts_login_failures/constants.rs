use s3lite_testkit::ldap_server::fake::Server as LdapServer;
use s3lite_services::cmd::{iam_system, site_replication_system};
use crate::cmd::tests::identity_world::{FORM, Who, lose_two_drives, plant_unreadable_document, start_with_users};
use crate::cmd::tests::server::{Reply, TestServer};
use s3lite_testkit::http_server::{HttpServer, Resp};
use s3lite_testkit::ldap_server::{standard_directory, tls};
use s3lite_testkit::ldap_server::standard_directory::{GROUPS, PEOPLE, SVC_DN, SVC_PW};
use s3lite_testkit::oidc_provider::Idp;
use serde_json::json;

pub(super) const CLIENT_ID: &str = "claim-client";

pub(super) const ROLE_CLIENT_ID: &str = "role-client";

pub(super) const GHOST_CLIENT_ID: &str = "ghost-client";

pub(super) const BROKEN_CLIENT_ID: &str = "broken-client";

pub(super) const DENY_POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Deny","Action":["sts:AssumeRoleWithWebIdentity"],"Resource":["*"]}]}"#;

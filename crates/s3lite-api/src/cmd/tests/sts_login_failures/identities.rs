use s3lite_testkit::ldap_server::fake::Server as LdapServer;
use s3lite_services::cmd::{iam_system, site_replication_system};
use crate::cmd::tests::identity_world::{FORM, Who, lose_two_drives, plant_unreadable_document, start_with_users};
use crate::cmd::tests::server::{Reply, TestServer};
use s3lite_testkit::http_server::{HttpServer, Resp};
use s3lite_testkit::ldap_server::{standard_directory, tls};
use s3lite_testkit::ldap_server::standard_directory::{GROUPS, PEOPLE, SVC_DN, SVC_PW};
use s3lite_testkit::oidc_provider::Idp;
use serde_json::json;
use crate::cmd::tests::sts_login_failures::constants::{BROKEN_CLIENT_ID, CLIENT_ID, GHOST_CLIENT_ID, ROLE_CLIENT_ID};
use crate::cmd::tests::sts_login_failures::login_policy::{claims, ldap_line};

/// The identity providers of the tests: a claim provider, a role provider with a policy and one whose policy is not defined, LDAP.
pub(super) struct Identities {
    pub(super) idp: Idp,
    pub(super) directory: LdapServer,
}

impl Identities {
pub(super) fn start() -> Identities {
        Identities { idp: Idp::start(), directory: LdapServer::dir(standard_directory::standard()) }
    }

pub(super) fn lines(&self) -> Vec<String> {
        let url = self.idp.config_url();
        vec![
            format!("identity_openid config_url={url} client_id={CLIENT_ID} client_secret=secret claim_name=policy user_id_claim=sub"),
            format!("identity_openid:corp config_url={url} client_id={ROLE_CLIENT_ID} client_secret=secret role_policy=readwrite"),
            format!("identity_openid:ghost config_url={url} client_id={GHOST_CLIENT_ID} client_secret=secret role_policy=nosuchpolicy"),
            format!("identity_openid:broken config_url={url} client_id={BROKEN_CLIENT_ID} client_secret=secret role_policy=brokenpolicy"),
            ldap_line(&self.directory),
        ]
    }

pub(super) fn claim_token(&self, policy: &str) -> String {
        self.idp.token(claims(&self.idp, CLIENT_ID, json!({"policy": policy})))
    }
}

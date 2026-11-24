//! Integration tests of `s3lite-idp` through its public contract only (`internal::config::{identity, policy}`).
//!
//! Everything runs in-process and offline: an OpenID provider and the plugin endpoints are served by a tiny HTTP
//! server on 127.0.0.1 and the fake OpenID provider of `s3lite-testkit`; the LDAP identity runs against the fake LDAP server
//! of the same crate, so there is one copy of the BER codec and the directory.
// Assertion tables count every `assert!` as a branch for the complexity lint; the tests are long on purpose.
#![expect(
    clippy::cognitive_complexity,
    clippy::too_many_lines,
    clippy::excessive_nesting,
    reason = "test tables"
)]

use s3lite_testkit::http_server as http;
use s3lite_testkit::ldap_server::standard_directory as testdir;
use s3lite_testkit::ldap_server::fake;
use s3lite_testkit::oidc_provider as idp;

pub(crate) mod async_http;
pub(crate) mod common;

pub(crate) mod jwt_algs;
pub(crate) mod keycloak;
pub(crate) mod ldap;
pub(crate) mod ldap_failures;
pub(crate) mod jwks;
pub(crate) mod openid;
pub(crate) mod openid_failures;
pub(crate) mod panics;
pub(crate) mod plugin_failures;
pub(crate) mod plugins;
pub(crate) mod validate;

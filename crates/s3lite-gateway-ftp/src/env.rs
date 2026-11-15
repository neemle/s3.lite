//! Process-wide server state the FTP / SFTP gateways read (hook seam, W4).
//!
//! The gateways are S3 clients of the server's own listener: they need the listener's port and TLS mode, the identity
//! store for the login flows (users, service accounts, LDAP bind, temporary credentials), the trace pipe, the TLS key
//! files and the build banner. Statics and the IAM system do not move into a library crate: the code calls [`env`] and
//! the root installs one implementation of [`GatewayEnv`] at bootstrap (`bootstrap::gateway_env::install_gateway_env`),
//! the same way `s3lite-types` does with `ServerEnv`.
//!
//! Before an environment is installed (library use, unit tests) every method answers with a safe default: port `9000`,
//! no TLS, empty region, no trace sink, the default remote-target transport, no TLS key files, and an identity store
//! that knows nobody (every login is refused, nothing is issued). The environment is installed at most once; later
//! calls are ignored (the root implementation is stateless and reads the live state on every call).
use crate::prelude::*;
use async_trait::async_trait;
use once_cell::sync::OnceCell;
use s3lite_auth::auth;
use s3lite_ctx::Ctx;
use s3lite_gostd::vendor::net_http::RoundTripper;
use s3lite_ldap::pkg::ldap::DNSearchResult;
use s3lite_madmin as madmin;

/// What the gateways need from the running server. Every method has the pre-start default documented in the module.
#[async_trait]
pub trait GatewayEnv: Send + Sync + 'static {
    /// `globalSrvPort`: the port of the S3 listener the gateways call (on 127.0.0.1).
    fn srv_port(&self) -> String {
        "9000".to_string()
    }
    /// `globalIsTLS`: the S3 listener speaks TLS.
    fn is_tls(&self) -> bool {
        false
    }
    /// `globalSite.Region()`: the region new buckets are created in.
    fn region(&self) -> String {
        String::new()
    }
    /// `globalLocalNodeName`: the node name stamped into trace entries.
    fn local_node_name(&self) -> String {
        String::new()
    }
    /// `serverDebugLog`: print the FTP control dialogue to stdout.
    fn debug_log(&self) -> bool {
        false
    }
    /// `(getPrivateKeyFile(), getPublicCertFile())`: the server's TLS key and certificate files.
    fn tls_key_files(&self) -> (String, String) {
        (String::new(), String::new())
    }
    /// `(SrvStoreName, SrvLicense, Version)` shown in the FTP welcome message.
    fn banner(&self) -> (String, String, String) {
        ("s3.lite".to_string(), "unknown".to_string(), "unknown".to_string())
    }
    /// The HTTP transport used to call the S3 listener (`NewRemoteTargetHTTPTransport(true)`).
    fn client_transport(&self) -> Arc<dyn RoundTripper> {
        s3lite_http::internal::http::ConnSettings::default().NewRemoteTargetHTTPTransport(true)()
    }
    /// `globalTrace.Publish`: hands a finished FTP / SFTP call to the trace pipe.
    fn publish_trace(&self, info: madmin::TraceInfo) {}
    /// `globalIAMSys.LDAPConfig.Enabled()`.
    fn ldap_enabled(&self) -> bool {
        false
    }
    /// `globalIAMSys.GetUser`: the built-in IAM user, `None` when there is none (or no IAM yet).
    async fn user(&self, name: &str) -> Option<auth::Credentials> {
        None
    }
    /// `globalIAMSys.getServiceAccount`: `Ok(None)` is "no such service account", any other failure is an `Err`.
    async fn service_account(&self, name: &str) -> Result<Option<auth::Credentials>> {
        Ok(None)
    }
    /// `LDAPConfig.Bind`: verifies the LDAP password; returns the user's DN lookup and group DNs.
    fn ldap_bind(&self, user: &str, password: &str) -> Result<(DNSearchResult, Vec<String>)> {
        Err(anyhow!("ldap authentication is not enabled"))
    }
    /// `LDAPConfig.LookupUserDN`: the DN lookup of a user without a password check.
    fn ldap_lookup(&self, user: &str) -> Result<(DNSearchResult, Vec<String>)> {
        Err(anyhow!("ldap authentication is not enabled"))
    }
    /// How many policies `PolicyDBGet` maps to the LDAP user DN and its groups (zero: the user may do nothing).
    async fn ldap_policy_count(&self, norm_dn: &str, groups: &[String]) -> Result<usize> {
        Ok(0)
    }
    /// `LDAPConfig.GetExpiryDuration("")`: the lifetime of credentials issued to LDAP users.
    fn ldap_expiry(&self) -> Result<Duration> {
        Err(anyhow!("ldap authentication is not enabled"))
    }
    /// Mints temporary credentials for an LDAP user from `claims` (signed with the root secret), makes `parent` their
    /// parent user and `groups` their groups, stores them (`SetTempUser`) and runs the site-replication hook.
    async fn issue_ldap_credentials(
        &self,
        claims: serde_json::Map<String, serde_json::Value>,
        parent: &str,
        groups: Vec<String>,
    ) -> Result<auth::Credentials> {
        Err(anyhow!("ldap authentication is not enabled"))
    }
}

/// The error of a refused login (`AuthTokenError::Authentication` of the root crate, same text).
pub fn authentication_failed() -> Error {
    anyhow!("Authentication failed, check your access credentials")
}

struct PreStartEnv;
impl GatewayEnv for PreStartEnv {}

static GATEWAY_ENV: OnceCell<&'static dyn GatewayEnv> = OnceCell::new();
static PRE_START: PreStartEnv = PreStartEnv;

/// Installs the gateway environment; returns false (and keeps the first one) when one is already installed.
pub fn set_env(env: &'static dyn GatewayEnv) -> bool {
    GATEWAY_ENV.set(env).is_ok()
}

/// The installed environment, or the pre-start defaults.
pub fn env() -> &'static dyn GatewayEnv {
    match GATEWAY_ENV.get() {
        Some(e) => *e,
        None => &PRE_START,
    }
}

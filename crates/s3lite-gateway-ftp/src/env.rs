//! What the FTP / SFTP gateways read from the running server: the [`GatewayEnv`] port and the [`GatewayCtx`] they share.
//!
//! The gateways are S3 clients of the server's own listener: they need the listener's port and TLS mode, the identity
//! store for the login flows (users, service accounts, LDAP bind, temporary credentials), the trace pipe, the TLS key
//! files and the build banner. Statics and the IAM system do not move into a library crate: the root builds one [`GatewayCtx`] over its implementation of [`GatewayEnv`] (`adapters::gateway_env`) and passes it
//! to the front ends; nothing is installed process-wide.
//!
//! [`DetachedEnv`] (library use, unit tests) answers every method with a safe default: port `9000`, no TLS, empty
//! region, no trace sink, the default remote-target transport, no TLS key files, and an identity store that knows
//! nobody (every login is refused, nothing is issued).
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

/// The environment of a gateway that is not attached to a server (library use, tests): every method keeps its default.
pub struct DetachedEnv;
impl GatewayEnv for DetachedEnv {}

/// What the FTP and SFTP front ends share between their sessions: the server facts ([`GatewayEnv`]), the HTTP transport
/// of the S3 listener (created on first use) and the trusted user CA key of `--sftp=trusted-user-ca-key=...`. One value
/// is built by the composition root and passed to `startFTPServer` / `startSFTPServer`; nothing is process-wide.
pub struct GatewayCtx {
    env: Arc<dyn GatewayEnv>,
    transport: OnceCell<Arc<dyn RoundTripper>>,
    trusted_ca: parking_lot::RwLock<Option<Arc<russh::keys::PublicKey>>>,
}

impl std::fmt::Debug for GatewayCtx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("GatewayCtx")
    }
}

impl GatewayCtx {
    pub fn new(env: Arc<dyn GatewayEnv>) -> Arc<GatewayCtx> {
        Arc::new(GatewayCtx { env, transport: OnceCell::new(), trusted_ca: parking_lot::RwLock::new(None) })
    }

    /// A gateway that is not attached to a server (see [`DetachedEnv`]).
    pub fn detached() -> Arc<GatewayCtx> {
        GatewayCtx::new(Arc::new(DetachedEnv))
    }

    pub fn env(&self) -> &dyn GatewayEnv {
        &*self.env
    }

    /// The transport the gateways call the S3 listener with (`env.client_transport()`, created on first use).
    pub fn client_transport(&self) -> Arc<dyn RoundTripper> {
        self.transport.get_or_init(|| self.env.client_transport()).clone()
    }

    /// The trusted user CA public key (`--sftp=trusted-user-ca-key=...`), if one was given.
    pub fn trusted_ca(&self) -> Option<Arc<russh::keys::PublicKey>> {
        self.trusted_ca.read().clone()
    }

    pub fn set_trusted_ca(&self, key: Option<Arc<russh::keys::PublicKey>>) {
        *self.trusted_ca.write() = key;
    }
}

//! The environment of `s3lite-gateway-ftp`: the FTP / SFTP gateways call the server's own S3 listener and need
//! the listener settings, the trace pipe, the TLS key files and the IAM system (users, service accounts, LDAP, temporary
//! credentials) of the root through the `GatewayEnv` port, because statics and the IAM system do not move into a library
//! crate. The implementation is stateless and reads the live process state; [`root_gateway_ctx`] wraps it for the front ends.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::cmd::App;
use s3lite_api::cmd::*;
use s3lite_gostd::vendor::net_http::RoundTripper;
use async_trait::async_trait;
use s3lite_auth::auth;
use s3lite_ctx::Ctx;
use s3lite_gateway_ftp::env::{GatewayCtx, GatewayEnv};
use s3lite_ldap::pkg::ldap::DNSearchResult;
use s3lite_madmin as madmin;
use std::sync::Arc;
use std::time::Duration;

struct RootGatewayEnv {
    app: App,
}

#[async_trait]
impl GatewayEnv for RootGatewayEnv {
    fn srv_port(&self) -> String {
        self.app.rt.srv_port.read().clone()
    }

    fn is_tls(&self) -> bool {
        self.app.rt.is_tls.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn region(&self) -> String {
        self.app.cfg.site.read().Region()
    }

    fn local_node_name(&self) -> String {
        self.app.rt.local_node_name.read().clone()
    }

    fn debug_log(&self) -> bool {
        *serverDebugLog
    }

    fn tls_key_files(&self) -> (String, String) {
        (getPrivateKeyFile(&self.app.rt), getPublicCertFile(&self.app.rt))
    }

    fn banner(&self) -> (String, String, String) {
        (SrvStoreName.to_string(), SrvLicense.to_string(), Version.to_string())
    }

    fn client_transport(&self) -> Arc<dyn RoundTripper> {
        NewRemoteTargetHTTPTransport(true)() as Arc<dyn RoundTripper>
    }

    fn publish_trace(&self, info: madmin::TraceInfo) {
        self.app.tele.trace.Publish(info)
    }

    fn ldap_enabled(&self) -> bool {
        self.app.iam.iam_sys.as_ref().map(|iam| iam.LDAPConfig.read().Enabled()).unwrap_or(false)
    }

    async fn user(&self, name: &str) -> Option<auth::Credentials> {
        let iam = self.app.iam.iam_sys.as_ref()?;
        let (ui, ok) = iam.GetUser(&Ctx::background(), name).await;
        if ok { Some(ui.Credentials) } else { None }
    }

    async fn service_account(&self, name: &str) -> anyhow::Result<Option<auth::Credentials>> {
        let iam = match self.app.iam.iam_sys.as_ref() {
            Some(iam) => iam,
            None => return Ok(None),
        };
        match iam.getServiceAccount(&Ctx::background(), name).await {
            Ok((sa, _)) => Ok(Some(sa.Credentials)),
            Err(err) if s3lite_errkit::has(&err, &IamError::NoSuchServiceAccount) => Ok(None),
            Err(err) => Err(err),
        }
    }

    fn ldap_bind(&self, user: &str, password: &str) -> anyhow::Result<(DNSearchResult, Vec<String>)> {
        let iam = self.app.iam.iam_sys.as_ref().ok_or_else(|| anyhow::anyhow!("IAM system is not initialized"))?;
        let r = iam.LDAPConfig.read().Bind(user, password)?;
        Ok(r)
    }

    fn ldap_lookup(&self, user: &str) -> anyhow::Result<(DNSearchResult, Vec<String>)> {
        let iam = self.app.iam.iam_sys.as_ref().ok_or_else(|| anyhow::anyhow!("IAM system is not initialized"))?;
        let r = iam.LDAPConfig.read().LookupUserDN(user)?;
        Ok(r)
    }

    async fn ldap_policy_count(&self, norm_dn: &str, groups: &[String]) -> anyhow::Result<usize> {
        let iam = self.app.iam.iam_sys.as_ref().ok_or_else(|| anyhow::anyhow!("IAM system is not initialized"))?;
        Ok(iam.PolicyDBGet(norm_dn, groups).await?.len())
    }

    fn ldap_expiry(&self) -> anyhow::Result<Duration> {
        let iam = self.app.iam.iam_sys.as_ref().ok_or_else(|| anyhow::anyhow!("IAM system is not initialized"))?;
        let d = iam.LDAPConfig.read().GetExpiryDuration("")?;
        Ok(d)
    }

    async fn issue_ldap_credentials(
        &self,
        mut claims: serde_json::Map<String, serde_json::Value>,
        parent: &str,
        groups: Vec<String>,
    ) -> anyhow::Result<auth::Credentials> {
        let iam = self.app.iam.iam_sys.as_ref().ok_or_else(|| anyhow::anyhow!("IAM system is not initialized"))?;
        let mut cred = auth::GetNewCredentialsWithMetadata(&mut claims, &self.app.iam.active_cred.read().SecretKey)?;

        // Set the parent of the temporary access key, this is useful in obtaining service accounts by this cred.
        cred.ParentUser = parent.to_string();

        // Set this value to LDAP groups, LDAP user can be part of large number of groups
        cred.Groups = groups;

        // Set the newly generated credentials, policyName is empty on purpose: LDAP policies are applied automatically
        // using their ldapUser, ldapGroups mapping.
        let updatedAt = iam.SetTempUser(&Ctx::background(), &cred.AccessKey, cred.clone(), "").await?;

        // Call hook for site replication.
        let r = self.app.repl.site_replication_sys.IAMChangeHook(madmin::SRIAMItem {
            Type: madmin::SRIAMItemSTSAcc.to_string(),
            STSCredential: Some(madmin::SRSTSCredential {
                AccessKey: cred.AccessKey.clone(),
                SecretKey: cred.SecretKey.clone(),
                SessionToken: cred.SessionToken.clone(),
                ParentUser: cred.ParentUser.clone(),
                ..Default::default()
            }),
            UpdatedAt: updatedAt,
            ..Default::default()
        }).await;
        replLogIf(&Ctx::background(), r.as_ref().err(), &[]);
        Ok(cred)
    }
}

/// The gateways' view of this server: one context to hand to `startFTPServer` / `startSFTPServer`.
pub fn root_gateway_ctx(app: App) -> Arc<GatewayCtx> {
    GatewayCtx::new(Arc::new(RootGatewayEnv { app }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_with_port(port: &str, tls: bool) -> App {
        let state: App = Box::leak(Box::new(AppState::new()));
        *state.rt.srv_port.write() = port.to_string();
        state.rt.is_tls.store(tls, std::sync::atomic::Ordering::SeqCst);
        state
    }

    #[test]
    fn each_gateway_context_reads_the_state_it_was_built_over() {
        let (a, b) = (root_gateway_ctx(state_with_port("9100", false)), root_gateway_ctx(state_with_port("9200", true)));
        assert_eq!((a.env().srv_port().as_str(), a.env().is_tls()), ("9100", false));
        assert_eq!((b.env().srv_port().as_str(), b.env().is_tls()), ("9200", true));
    }
}

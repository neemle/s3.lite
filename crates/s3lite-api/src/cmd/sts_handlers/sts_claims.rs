use crate::cmd::*;
use crate::prelude::*;
use s3lite_urlkit as url;
use crate::internal::config::identity::ldap as idldap;
use crate::domain::kernel::net as gonet;
use crate::pkg::ldap as xldap;
use crate::internal::config::identity::plugin as idplugin;
use s3lite_time::Timestamp;
use crate::pkg::{policy, wildcard};
use http::Method;
use crate::cmd::rest_kit;
use crate::cmd::rest_kit::routes::{RouteReq, RouteTable};
use s3lite_types::reloc::iam::{EXP_CLAIM, LDAP_ACTUAL_USER, LDAP_ATTRIB_PREFIX, LDAP_USER, LDAP_USER_N};
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult, RestReq};
use crate::internal::{arn, auth, logger};
use crate::internal::config::identity::openid;
use crate::admin_types;
use s3lite_ctx::Ctx;
use sha2::{Digest, Sha256};
use crate::cmd::sts_handlers::constants::{MAX_STS_SESSION_POLICY_SIZE, STS_POLICY, STS_REVOKE_TOKEN_TYPE};

// int((time.Minute / stsLDAPLoginBurst) / time.Second)

#[derive(Debug, Clone, Default)]
pub struct StsClaims(pub HashMap<String, serde_json::Value>);

// map[string]any

impl std::ops::Deref for StsClaims {
    type Target = HashMap<String, serde_json::Value>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for StsClaims {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl StsClaims {
// helper: auth.GetNewCredentialsWithMetadata takes a serde_json::Map
    pub(crate) fn to_map(&self) -> serde_json::Map<String, serde_json::Value> {
        self.0.iter().map(|(k, value)| (k.clone(), value.clone())).collect()
    }

pub(crate) fn populate_session_policy(&mut self, form: &url::Values) -> Result<()> {
        let session_policy_str = form.get_value(STS_POLICY);
        if session_policy_str.len() == 0 {
            return Ok(());
        }

        let session_policy = parse_session_policy_strict_bytes(session_policy_str.as_bytes())?;

        let policy_buf = serde_json::to_vec(&session_policy).expect("a parsed policy has a JSON form");

        // https://docs.aws.amazon.com/STS/latest/APIReference/API_AssumeRoleWithWebIdentity.html
        // https://docs.aws.amazon.com/STS/latest/APIReference/API_AssumeRole.html
        // The plain text that you use for both inline and managed session
        // policies shouldn't exceed maxSTSSessionPolicySize characters.
        if policy_buf.len() > MAX_STS_SESSION_POLICY_SIZE {
            return Err(anyhow::Error::new(IamError::SessionPolicyTooLarge));
        }

        use base64::Engine;
        self.0.insert(
            policy::SESSION_POLICY_NAME.to_string(),
            serde_json::Value::String(base64::engine::general_purpose::STANDARD.encode(&policy_buf)),
        );
        Ok(())
    }

/// Records the kind of token revocation the request asks for, if it asks for one.
    pub(crate) fn populate_revoke_type(&mut self, form: &url::Values) {
        let token_revoke_type = form.get_value(STS_REVOKE_TOKEN_TYPE);
        if token_revoke_type != "" {
            self.insert(TOKEN_REVOKE_TYPE_CLAIM.to_string(), serde_json::json!(token_revoke_type));
        }
    }
}

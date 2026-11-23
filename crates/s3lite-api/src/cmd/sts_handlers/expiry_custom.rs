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
use crate::cmd::sts_handlers::constants::MAX_INTERMEDIATE_C_AS;
use crate::cmd::sts_handlers::sts_claims::StsClaims;
use crate::cmd::sts_handlers::client_certs::ClientCerts;

/// Sorts the peer certificates in leaf and CA certificates. An unparsable certificate is ignored. Returns the number of CA
/// certificates when it is more than the limit.
pub(super) fn sort_client_certs(peers: &[impl AsRef<[u8]>]) -> std::result::Result<ClientCerts, usize> {
    let mut certs = ClientCerts { leaves: Vec::new(), intermediates: Vec::new() };
    for der in peers {
        let Ok(cert) = s3lite_tlskit::summarize(der.as_ref()) else { continue };
        if !cert.is_ca {
            certs.leaves.push((der.as_ref().to_vec(), cert));
        } else if certs.intermediates.len() < MAX_INTERMEDIATE_C_AS {
            certs.intermediates.push(der.as_ref().to_vec());
        } else {
            return Err(MAX_INTERMEDIATE_C_AS);
        }
    }
    Ok(certs)
}

/// The expiry of the credentials of a certificate: the configured one, but not beyond the certificate itself (we must not
/// issue credentials that out-live the certificate).
pub fn cert_expiry(configured: chrono::Duration, not_after: Timestamp, now: Timestamp) -> chrono::Duration {
    configured.min(not_after.signed_duration_since(*now))
}

/// The expiry in seconds of the credentials of a custom token login: the minimum of the requested value (when there is one)
/// and the value allowed by the authentication plugin.
pub fn custom_token_expiry(requested: Option<i64>, max_validity_seconds: i64) -> i64 {
    requested.map_or(max_validity_seconds, |requested| requested.min(max_validity_seconds))
}

/// The claims of the credentials of a custom token login: the expiry, the user, the role, and all the claims of the plugin
/// that do not replace one of these.
pub(super) fn custom_token_claims(claims: &mut StsClaims, success: &idplugin::AuthNSuccessResponse, role_arn: &arn::ARN, parent_user: &str, expiry: i64) {
    claims.insert(EXP_CLAIM.to_string(), serde_json::json!((utc_now() + chrono::Duration::seconds(expiry)).timestamp()));
    claims.insert(SUB_CLAIM.to_string(), serde_json::json!(parent_user));
    claims.insert(ROLE_ARN_CLAIM.to_string(), serde_json::json!(role_arn.string()));
    claims.insert(PARENT_CLAIM.to_string(), serde_json::json!(parent_user));
    for (k, value) in &success.claims {
        claims.entry(k.clone()).or_insert_with(|| value.clone());
    }
}

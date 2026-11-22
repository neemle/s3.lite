//! Items lowered out of `cmd/auth_handler/part_01_is_request_jwt` so that the crates form a DAG (services split, phase A).

use base64::Engine;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::cmd::AuthCtx;
use s3lite_rpc_proto::cmd::AuthTokenError;
use anyhow::Result;
use crate::cmd::SESSION_POLICY_NAME_EXTRACTED;
use crate::cmd::auth_n_log_if;
use s3lite_auth::auth;
use s3lite_auth::jwt as xjwt;
use crate::internal::logger;
use s3lite_policy::domain::policy;

pub fn get_claims_from_token_with_secret_with(auth: &AuthCtx<'_>, token: &str, secret: &str) -> Result<xjwt::MapClaims> {
    // JWT token for x-amz-security-token is signed with admin
    // secret key, temporary credentials become invalid if
    // server admin credentials change. This is done to ensure
    // that clients cannot decode the token using the temp
    // secret keys and generate an entirely new claim by essentially
    // hijacking the policies. We need to make sure that this is
    // based on admin credential such that token cannot be decoded
    // on the client side and is treated like an opaque value.
    let mut claims = match auth::extract_claims(token, secret) {
        Ok(extracted) => extracted,
        Err(_err) => {
            use subtle::ConstantTimeEq;
            if secret.as_bytes().ct_eq(auth.iam.active_cred.read().secret_key.as_bytes()).unwrap_u8() == 1 {
                return Err(AuthTokenError::Authentication.into());
            }
            match auth::extract_claims(token, &auth.iam.active_cred.read().secret_key) {
                Ok(extracted) => extracted,
                Err(_err) => return Err(AuthTokenError::Authentication.into()),
            }
        }
    };

    // If AuthZPlugin is set, return without any further checks.
    if auth.iam.authz_plugin().is_some() {
        return Ok(claims);
    }

    // Check if a session policy is set. If so, decode it here.
    let (sp, spok) = claims.lookup(policy::SESSION_POLICY_NAME);
    if spok {
        // Looks like subpolicy is set and is a string, if set then its
        // base64 encoded, decode it. Decoding fails reject such
        // requests.
        let sp_bytes = match base64::engine::general_purpose::STANDARD.decode(sp) {
            Ok(bytes) => bytes,
            Err(err) => {
                // Base64 decoding fails, we should log to indicate
                // something is malforming the request sent by client.
                auth_n_log_if(&GLOBAL_CONTEXT, anyhow::Error::from(err), &[logger::ERROR_KIND]);
                return Err(AuthTokenError::Authentication.into());
            }
        };
        claims.map_claims.insert(SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::Value::String(String::from_utf8_lossy(&sp_bytes).to_string()));
    }

    Ok(claims)
}

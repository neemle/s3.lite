//! PORT OF go-src/cmd/sts-handlers.go (1469 lines)

#![warn(unused_must_use)]

// sn! turns a method value `sts.Name` into the native handler of an STS route (`async fn Name(&self, c: AdminCall, claims:
// &mut stsClaims) -> AdminResult`): the claims the handler fills go to the audit entry, without the keys in `$filter`.
macro_rules! sn {
    ($app:expr_2021, $api:expr_2021, $name:ident, $name_label:literal, $label:expr_2021, $filter:expr_2021) => {{
        let api = $api;
        rest_kit::sts_native($app, concat!("stsAPIHandlers.", $name_label), $label, $filter, move |call| {
            Box::pin(async move {
                let mut claims = StsClaims::default();
                let result = api.$name(call, &mut claims).await;
                (result, claims.0)
            })
        })
    }};
}

mod constants;
mod sts_claims;
mod sts_api_handlers;
mod sts_api_handlers_assume_sso;
mod sts_api_handlers_assume_client;
mod stsldap_login;
mod expiry_custom;
mod sts_ldap_login_rate_limiter;
mod sts_ldap_login_reservation;
mod sts_ldap_login_key_limiter_set_inner;
mod sts_ldap_login_key_limiter_set;
mod sts_ldap_login_key_limiter;
mod sts_ldap_login_key_reservation;
mod sts_ldap_error;
mod client_certs;

pub(crate) use constants::{
    ASSUME_ROLE, AUD_CLAIM, CLIENT_CERTIFICATE, CLIENT_GRANTS, CUSTOM_TOKEN_IDENTITY, ISS_CLAIM,
    LDAP_IDENTITY, MAX_STS_SESSION_POLICY_SIZE, STS_ACTION, STS_API_VERSION, STS_DURATION_SECONDS,
    STS_LDAP_LOGIN_BURST, STS_LDAP_LOGIN_ENTRY_TTL, STS_LDAP_LOGIN_RETRY_AFTER_SEC,
    STS_LDAP_PASSWORD, STS_LDAP_USERNAME, STS_POLICY, STS_REVOKE_TOKEN_TYPE, STS_ROLE_ARN,
    STS_TOKEN, STS_VERSION, STS_WEB_IDENTITY_ACCESS_TOKEN, STS_WEB_IDENTITY_TOKEN, WEB_IDENTITY,
};
pub use sts_claims::StsClaims;
pub use sts_api_handlers::StsAPIHandlers;
pub use stsldap_login::{
    api_to_sts_error, get_stsldap_login_canonical_ip, get_stsldap_login_peer_addr,
    get_stsldap_login_source_ip, get_stsldap_trusted_proxy_source_ip, ldap_off_runtime,
    new_stsldap_login_rate_limiter, openid_parent_user, sso_token_err_code, sts_routes,
};
pub(crate) use stsldap_login::{ldap_bind_error_to_sts, new_stsldap_login_key_limiter_set, reserve_stsldap_login};
pub use expiry_custom::{cert_expiry, custom_token_expiry};
pub use sts_ldap_login_rate_limiter::StsLDAPLoginRateLimiter;
pub use sts_ldap_login_reservation::StsLDAPLoginReservation;
pub(crate) use sts_ldap_login_key_limiter_set_inner::StsLDAPLoginKeyLimiterSetInner;
pub(crate) use sts_ldap_login_key_limiter_set::StsLDAPLoginKeyLimiterSet;
pub(crate) use sts_ldap_login_key_limiter::StsLDAPLoginKeyLimiter;
pub(crate) use sts_ldap_login_key_reservation::StsLDAPLoginKeyReservation;
pub(crate) use sts_ldap_error::StsLdapError;
pub use s3lite_types::reloc::iam::EXP_CLAIM;
pub use s3lite_types::reloc::iam::LDAP_ACTUAL_USER;
pub use s3lite_types::reloc::iam::LDAP_ATTRIB_PREFIX;
pub use s3lite_types::reloc::iam::LDAP_USER;
pub use s3lite_types::reloc::iam::LDAP_USER_N;

use constants::{MAX_INTERMEDIATE_C_AS};
use stsldap_login::{check_sts_action, check_sts_version, ldap_claims, sso_response, string_claim};
use expiry_custom::{custom_token_claims, sort_client_certs};
use client_certs::{ClientCerts};

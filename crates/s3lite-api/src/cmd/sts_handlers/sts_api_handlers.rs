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
use crate::cmd::sts_handlers::constants::{ASSUME_ROLE, STS_ACTION, STS_DURATION_SECONDS, STS_LDAP_LOGIN_BURST, STS_LDAP_LOGIN_ENTRY_TTL};
use crate::cmd::sts_handlers::sts_claims::StsClaims;
use crate::cmd::sts_handlers::stsldap_login::{api_to_sts_error, check_sts_action, check_sts_version, new_stsldap_login_rate_limiter};
use crate::cmd::sts_handlers::sts_ldap_login_rate_limiter::StsLDAPLoginRateLimiter;

// stsAPIHandlers implements and provides http handlers for AWS STS API.
#[derive(Clone, Copy)]
pub struct StsAPIHandlers {
    /// The process state the handlers read (an explicit dependency, not a process-wide accessor).
    pub app: &'static AppState,
    /// The ports of the node facts and the configuration snapshots this handler set reads (DOS-106).
    pub host: HostPorts<'static>,
    /// The per-source limiter of the LDAP login attempts of this handler set (Go: `globalSTSLDAPLoginRateLimiter`).
    pub ldap_login_limiter: &'static StsLDAPLoginRateLimiter,
}

impl StsAPIHandlers {
/// The handlers of one router: they own a fresh LDAP login limiter (it lives as long as the router, which is the
    /// process).
    pub fn new(app: &'static AppState) -> StsAPIHandlers {
        let limiter = new_stsldap_login_rate_limiter(Duration::from_secs(60) / (STS_LDAP_LOGIN_BURST as u32), STS_LDAP_LOGIN_BURST, STS_LDAP_LOGIN_ENTRY_TTL);
        StsAPIHandlers { app, host: app.host_ports(), ldap_login_limiter: Box::leak(Box::new(limiter)) }
    }

/// What authentication and authorization read: the IAM and configuration state of this handler set.
    pub fn auth(&self) -> AuthCtx<'static> {
        AuthCtx::of(self.app)
    }
}

impl StsAPIHandlers {
/// The temporary credentials for the claims, signed with the signing key of the server.
    pub(super) fn new_temp_cred(&self, call: &AdminCall, claims: &StsClaims) -> std::result::Result<auth::Credentials, AdminErr> {
        let secret = get_token_signing_key(&self.auth()).map_err(|error| call.sts_fail(ERR_STS_INTERNAL_ERROR, &error))?;
        auth::get_new_credentials_with_metadata(&mut claims.to_map(), &secret).map_err(|error| call.sts_fail(ERR_STS_INTERNAL_ERROR, &error))
    }

/// Stores the temporary credentials (with the policy they are bound to, if any) and returns the time of the update.
    pub(super) async fn store_temp_cred(&self, call: &AdminCall, cred: &auth::Credentials, policy_name: &str) -> std::result::Result<Timestamp, AdminErr> {
        self.app.iam.iam_sys.set_temp_user(&call.ctx, &cred.access_key, cred.clone(), policy_name).await.map_err(|error| call.sts_fail(ERR_STS_INTERNAL_ERROR, &error))
    }

/// Tells the other sites of a site replication about the credentials (a failure of that is logged, the login goes on).
    pub(super) async fn replicate_temp_cred(&self, ctx: &Ctx, cred: &auth::Credentials, policy_name: &str, updated_at: Timestamp) {
        let item = admin_types::SRIAMItem {
            type_: admin_types::SRIAM_ITEM_STS_ACC.to_string(),
            sts_credential: Some(admin_types::SRSTSCredential {
                access_key: cred.access_key.clone(),
                secret_key: cred.secret_key.clone(),
                session_token: cred.session_token.clone(),
                parent_user: cred.parent_user.clone(),
                parent_policy_mapping: policy_name.to_string(),
            }),
            updated_at: updated_at,
            ..Default::default()
        };
        repl_log_if(ctx, self.app.repl.site_replication_sys.iam_change_hook(item).await.err().as_ref(), &[]);
    }

// AssumeRole - implementation of AWS STS API AssumeRole to get temporary
    // credentials for regular users on s3.lite.
    // https://docs.aws.amazon.com/STS/latest/APIReference/API_AssumeRole.html
    pub(crate) async fn assume_role(&self, mut call: AdminCall, claims: &mut StsClaims) -> AdminResult {
        // Check auth here (the form is parsed after it), but return failure only after we are able to validate that it is a
        // valid STS request, so that we are able to send an appropriate audit log.
        let body = call.sts_body().await.map_err(|error| call.sts_fail(ERR_STS_INVALID_PARAMETER_VALUE, &error))?;
        let (user, api_err_code) = signed_sts_caller(&self.auth(), &call.ctx, &call.head, &body).await;
        let form = call.sts_form(&body).map_err(|error| call.sts_fail(ERR_STS_INVALID_PARAMETER_VALUE, &error))?;
        check_sts_version(&call, &form)?;
        check_sts_action(&call, &form.get_value(STS_ACTION), &[ASSUME_ROLE])?;

        // Validate the authentication result here so that failures will be audit-logged.
        if api_err_code != ERR_NONE {
            // Borrow the description error from the API error code
            return Err(call.sts_fail_msg(api_to_sts_error(api_err_code), ERROR_CODES.to_api_err(api_err_code).description));
        }

        let cred = self.assume_role_cred(&call, &form, &user, claims).await?;
        let updated_at = self.store_temp_cred(&call, &cred, "").await?;
        // Call hook for site replication.
        if cred.parent_user != self.app.iam.active_cred.read().access_key {
            self.replicate_temp_cred(&call.ctx, &cred, "", updated_at).await;
        }

        let mut assume_role_response = AssumeRoleResponse { result: AssumeRoleResult { credentials: cred, ..Default::default() }, ..Default::default() };
        assume_role_response.response_metadata.request_id = call.request_id();
        call.ok_xml(encode_response(&assume_role_response))
    }

/// The claims of the temporary credentials of the user and the credentials: their parent is the user, so that the access
    /// policy is inherited from `user.AccessKey`.
    pub(super) async fn assume_role_cred(&self, call: &AdminCall, form: &url::Values, user: &auth::Credentials, claims: &mut StsClaims) -> std::result::Result<auth::Credentials, AdminErr> {
        claims.populate_session_policy(form).map_err(|err| call.sts_fail(ERR_STS_INVALID_PARAMETER_VALUE, &err))?;
        let duration = openid::get_default_expiration(&form.get_value(STS_DURATION_SECONDS)).map_err(|err| call.sts_fail(ERR_STS_INVALID_PARAMETER_VALUE, &err))?;

        claims.insert(EXP_CLAIM.to_string(), serde_json::json!((utc_now() + chrono::Duration::from_std(duration).unwrap_or_default()).timestamp()));
        claims.insert(PARENT_CLAIM.to_string(), serde_json::json!(user.access_key));
        let iam_store = self.app.iam.try_store();
        let Some(iam_store) = iam_store else {
            return Err(call.sts_fail(ERR_STSIAM_NOT_INITIALIZED, &anyhow::Error::new(IamError::IAMNotInitialized)));
        };
        set_iam_parent_revocation_claim(&self.auth(), &call.ctx, &*iam_store.iam_storage_api, &user.access_key, &mut claims.0).await.map_err(|err| call.sts_fail(ERR_STS_INTERNAL_ERROR, &err))?;
        claims.populate_revoke_type(form);

        // Validate that user.AccessKey's policies can be retrieved - it may not
        // be in case the user is disabled.
        self.app.iam.iam_sys.policy_db_get(&user.access_key, &user.groups).await.map_err(|err| call.sts_fail(ERR_STS_INVALID_PARAMETER_VALUE, &err))?;

        // The server signed the request that is answered, so it can sign the credentials of the answer: a failure is the one of the
        // request.
        self.new_temp_cred(call, claims).map(|cred| auth::Credentials { parent_user: user.access_key.clone(), ..cred })
    }

pub(crate) async fn assume_role_with_sso(&self, mut call: AdminCall, claims: &mut StsClaims) -> AdminResult {
        let form = call.sts_read_form().await?;
        self.assume_role_sso(&call, &form, claims).await
    }
}

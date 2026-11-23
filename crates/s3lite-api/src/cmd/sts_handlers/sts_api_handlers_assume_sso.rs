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
use crate::cmd::sts_handlers::constants::{CLIENT_GRANTS, ISS_CLAIM, LDAP_IDENTITY, STS_ACTION, STS_DURATION_SECONDS, STS_LDAP_PASSWORD, STS_LDAP_USERNAME, STS_ROLE_ARN, STS_TOKEN, STS_WEB_IDENTITY_ACCESS_TOKEN, STS_WEB_IDENTITY_TOKEN, WEB_IDENTITY};
use crate::cmd::sts_handlers::sts_claims::StsClaims;
use crate::cmd::sts_handlers::sts_api_handlers::StsAPIHandlers;
use crate::cmd::sts_handlers::stsldap_login::{check_sts_action, check_sts_version, ldap_bind_error_to_sts, ldap_claims, ldap_off_runtime, openid_parent_user, reserve_stsldap_login, sso_response, sso_token_err_code, string_claim};

impl StsAPIHandlers {
/// The role of the request and whether its policy applies. RoleARN parameter processing: If a role ARN is given in the
    /// request, we use that and validate the authentication request. If not, we assume this is an STS request for a claim
    /// based IDP (if one is present) and use `openid.DummyRoleARN`. Currently, we do not support multiple claim based IDPs,
    /// as there is no defined parameter to disambiguate the intended IDP in this STS request.
    pub(super) fn sso_role(&self, call: &AdminCall, form: &url::Values) -> std::result::Result<(arn::ARN, bool), AdminErr> {
        let role_arn_str = form.get_value(STS_ROLE_ARN);
        if role_arn_str == "" {
            return Ok((openid::DUMMY_ROLE_ARN.clone(), false));
        }
        match self.app.iam.iam_sys.get_role_policy(&role_arn_str) {
            Ok((role_arn, _)) => Ok((role_arn, true)),
            // If there is no claim-based provider configured, then an unrecognized roleArn is an error.
            Err(error) if self.app.iam.iam_sys.iam_policy_claim_name_open_id().trim() == "" => Err(call.sts_fail_msg(ERR_STS_INVALID_PARAMETER_VALUE, format!("Error processing {STS_ROLE_ARN} parameter: {error}"))),
            // If there *is* a claim-based provider configured, then treat an unrecognized roleArn the same as no roleArn at
            // all. This is to support clients like the AWS SDKs or CLI that will not allow an AssumeRoleWithWebIdentity call
            // without a RoleARN parameter - for these cases the user can supply a dummy ARN, which s3.lite will ignore.
            Err(_) => Ok((openid::DUMMY_ROLE_ARN.clone(), false)),
        }
    }

/// Validates the token (JWT) of the request: the client ID in the claims must match the one associated with the role ARN.
    /// The claims of the token are added to `claims`.
    pub(super) async fn validate_sso_token(&self, call: &AdminCall, form: &url::Values, role_arn: arn::ARN, claims: &mut StsClaims) -> std::result::Result<(), AdminErr> {
        let mut token = form.get_value(STS_TOKEN);
        if token == "" {
            token = form.get_value(STS_WEB_IDENTITY_TOKEN);
        }
        let access_token = form.get_value(STS_WEB_IDENTITY_ACCESS_TOKEN);
        let dsecs = form.get_value(STS_DURATION_SECONDS);
        // Validate takes a serde_json::Map and is async: awaited while holding the config read lock, as Go does.
        let mut claims_map = claims.to_map();
        let validated = {
            let config = self.app.iam.iam_sys.open_id_config().read();
            config.ensure_valid(role_arn, openid::LoginTokens { id_token: &token, access_token: &access_token, duration_seconds: &dsecs }, &mut claims_map).await
        };
        claims.0.extend(claims_map);
        validated.map_err(|error| call.sts_fail(sso_token_err_code(&error, &form.get_value(STS_ACTION)), &error))
    }

/// The policy of the credentials, as the name the claims of the login carry. With a role policy provider the role is a
    /// claim and the policy of the role applies (the name is empty). Otherwise the policies come from the claims of the JWT:
    /// this is a s3.lite STS API specific value, that should be set and configured on the identity provider as part of the
    /// JWT custom claims.
    pub(super) async fn sso_policy(&self, call: &AdminCall, role_arn: &arn::ARN, is_role_policy_provider: bool, claims: &mut StsClaims) -> std::result::Result<String, AdminErr> {
        if is_role_policy_provider {
            // If roleArn is used, we set it as a claim, and use the associated policy when credentials are used.
            claims.insert(ROLE_ARN_CLAIM.to_string(), serde_json::json!(role_arn.string()));
            return Ok(String::new());
        }
        let claim_name = self.app.iam.iam_sys.iam_policy_claim_name_open_id();
        let (policy_set, ok) = policy::get_policies_from_claims(&claims.0, &claim_name);
        let policies = policy_set.to_slice().join(",");
        let policy_name = if ok { self.app.iam.iam_sys.current_policies(&policies).await.map_err(|error| call.sts_fail(ERR_STS_INTERNAL_ERROR, &error))? } else { String::new() };
        if self.app.iam.authz_plugin().is_none() {
            if !ok {
                return Err(call.sts_fail_msg(ERR_STS_INVALID_PARAMETER_VALUE, format!("{claim_name} claim missing from the JWT token, credentials will not be generated")));
            }
            if policy_name == "" {
                return Err(call.sts_fail_msg(ERR_STS_INVALID_PARAMETER_VALUE, format!("None of the given policies (`{policies}`) are defined, credentials will not be generated")));
            }
        }
        claims.insert(claim_name, serde_json::json!(policy_name));
        Ok(policy_name)
    }

/// The policies of a role, which must be defined when there is no authorization plugin.
    pub(super) async fn role_policy(&self, call: &AdminCall, role_arn_str: &str) -> std::result::Result<String, AdminErr> {
        let (_, policy_name) = self.app.iam.iam_sys.get_role_policy(role_arn_str).map_err(|error| call.sts_fail(ERR_STS_ACCESS_DENIED, &error))?;
        if self.app.iam.authz_plugin().is_none() {
            // if authZ is not set - we expect the policies to be present.
            let current = self.app.iam.iam_sys.current_policies(&policy_name).await.map_err(|error| call.sts_fail(ERR_STS_INTERNAL_ERROR, &error))?;
            if current == "" {
                return Err(call.sts_fail_msg(ERR_STS_INVALID_PARAMETER_VALUE, format!("None of the given policies (`{policy_name}`) are defined, credentials will not be generated")));
            }
        }
        Ok(policy_name)
    }

/// Denies the request when the policy that the user intends to bind has a `sts:DurationSeconds` condition that is not
    /// satisfied.
    pub(super) async fn check_sso_duration(&self, call: &AdminCall, form: &url::Values, policy_name: &str, cred: &auth::Credentials) -> std::result::Result<(), AdminErr> {
        let policy = if policy_name == "" { self.role_policy(call, &form.get_value(STS_ROLE_ARN)).await? } else { policy_name.to_string() };
        let args = policy::Args {
            deny_only: true,
            action: policy::ASSUME_ROLE_WITH_WEB_IDENTITY_ACTION.into(),
            condition_values: get_sts_condition_values(form, "", cred),
            claims: cred.claims.clone(),
            ..Default::default()
        };
        if !self.app.iam.iam_sys.does_policy_allow(&policy, args).await {
            return Err(call.sts_fail_msg(ERR_STS_ACCESS_DENIED, "this user does not have enough permission"));
        }
        Ok(())
    }

/// AssumeRoleWithSSO, with the form of the request parsed: the login with the token of an identity provider (client grants
    /// or web identity), or an LDAP login that came as a form post.
    pub(super) async fn assume_role_sso(&self, call: &AdminCall, form: &url::Values, claims: &mut StsClaims) -> AdminResult {
        check_sts_version(call, form)?;
        let action = form.get_value(STS_ACTION);
        if action == LDAP_IDENTITY {
            return self.ldap_login(call, form, claims).await;
        }
        check_sts_action(call, &action, &[CLIENT_GRANTS, WEB_IDENTITY])?;

        let (role_arn, is_role_policy_provider) = self.sso_role(call, form)?;
        if !self.app.iam.iam_sys.initialized() {
            return Err(call.sts_fail(ERR_STSIAM_NOT_INITIALIZED, &anyhow::Error::new(IamError::IAMNotInitialized)));
        }
        self.validate_sso_token(call, form, role_arn.clone(), claims).await?;
        let policy_name = self.sso_policy(call, &role_arn, is_role_policy_provider, claims).await?;
        claims.populate_revoke_type(form);
        claims.populate_session_policy(form).map_err(|err| call.sts_fail(ERR_STS_INVALID_PARAMETER_VALUE, &err))?;
        let mut credentials = self.new_temp_cred(call, claims)?;

        // https://openid.net/specs/openid-connect-core-1_0.html#ClaimStability
        // claim is only considered stable when subject and iss are used together this is to ensure that ParentUser doesn't
        // change and we get to use parentUser as per the requirements for service accounts for OpenID based logins.
        let sub_from_token = string_claim(claims, SUB_CLAIM);
        if sub_from_token == "" {
            return Err(call.sts_fail_msg(ERR_STS_INVALID_PARAMETER_VALUE, "STS JWT Token has `sub` claim missing, `sub` claim is mandatory"));
        }
        credentials.parent_user = openid_parent_user(&sub_from_token, &string_claim(claims, ISS_CLAIM));
        self.check_sso_duration(call, form, &policy_name, &credentials).await?;

        let updated_at = self.store_temp_cred(call, &credentials, &policy_name).await?;
        // Call hook for site replication.
        self.replicate_temp_cred(&call.ctx, &credentials, &policy_name, updated_at).await;
        call.ok_xml(sso_response(&action, credentials, sub_from_token, call.request_id()))
    }

// AssumeRoleWithWebIdentity - implementation of AWS STS API supporting OAuth2.0
    // users from web identity provider such as Facebook, Google, or any OpenID
    // Connect-compatible identity provider.
    //
    // Eg:-
    //
    //	$ curl https://s3.lite:9000/?Action=AssumeRoleWithWebIdentity&WebIdentityToken=<jwt>
    pub(crate) async fn assume_role_with_web_identity(&self, call: AdminCall, claims: &mut StsClaims) -> AdminResult {
        self.assume_role_with_sso(call, claims).await
    }

// AssumeRoleWithClientGrants - implementation of AWS STS extension API supporting
    // OAuth2.0 client credential grants.
    //
    // Eg:-
    //
    //	$ curl https://s3.lite:9000/?Action=AssumeRoleWithClientGrants&Token=<jwt>
    pub(crate) async fn assume_role_with_client_grants(&self, call: AdminCall, claims: &mut StsClaims) -> AdminResult {
        self.assume_role_with_sso(call, claims).await
    }
}

impl StsAPIHandlers {
// AssumeRoleWithLDAPIdentity - implements user auth against LDAP server
    pub async fn assume_role_with_ldap_identity(&self, mut call: AdminCall, claims: &mut StsClaims) -> AdminResult {
        let form = call.sts_read_form().await?;
        self.ldap_login(&call, &form, claims).await
    }

/// Binds the user to the LDAP server, within the limit of login attempts of the source: the bind and the lookups of the
    /// user and its groups. A bind that fails because of the user or the password counts as an attempt, one that fails
    /// because of the server does not.
    pub(super) async fn ldap_bind(&self, call: &AdminCall, username: &str, password: &str) -> std::result::Result<(xldap::DNSearchResult, Vec<String>), AdminErr> {
        let Some(login_reservation) = reserve_stsldap_login(self.ldap_login_limiter, &self.app.iam, &call.request) else {
            return Err(call.sts_throttled());
        };
        // defer loginReservation.Cancel()
        let mut login_reservation = scopeguard::guard(login_reservation, |mut lr| lr.cancel());

        let (bind_user, bind_password) = (username.to_string(), password.to_string());
        let ldap_config: &'static _ = self.app.iam.iam_sys.ldap_config();
        let bound = ldap_off_runtime(ldap_config, move |config| config.bind(&bind_user, &bind_password)).await;
        let error = match bound {
            Ok(found) => {
                login_reservation.cancel();
                return Ok(found);
            }
            Err(error) => error,
        };
        let (err_code, err_resp) = ldap_bind_error_to_sts(&error);
        if err_code == ERR_STS_UPSTREAM_ERROR {
            login_reservation.cancel();
            sts_log_if(&call.ctx, Some(&error), &[logger::ERROR_KIND]);
        } else {
            login_reservation.commit();
        }
        Err(call.sts_fail_opt(err_code, err_resp.as_ref()))
    }

/// The LDAP login, with the form of the request parsed.
    pub(super) async fn ldap_login(&self, call: &AdminCall, form: &url::Values, claims: &mut StsClaims) -> AdminResult {
        check_sts_version(call, form)?;
        let (ldap_username, ldap_password) = (form.get_value(STS_LDAP_USERNAME), form.get_value(STS_LDAP_PASSWORD));
        if ldap_username == "" || ldap_password == "" {
            return Err(call.sts_fail_msg(ERR_STS_MISSING_PARAMETER, "LDAPUsername and LDAPPassword cannot be empty"));
        }
        check_sts_action(call, &form.get_value(STS_ACTION), &[LDAP_IDENTITY])?;
        claims.populate_session_policy(form).map_err(|err| call.sts_fail(ERR_STS_INVALID_PARAMETER_VALUE, &err))?;
        if !self.app.iam.iam_sys.initialized() {
            return Err(call.sts_fail(ERR_STSIAM_NOT_INITIALIZED, &anyhow::Error::new(IamError::IAMNotInitialized)));
        }

        let (lookup_result, group_dist_names) = self.ldap_bind(call, &ldap_username, &ldap_password).await?;
        self.check_ldap_policies(call, &lookup_result, &group_dist_names).await?;

        let expiry_dur = self.app.iam.iam_sys.ldap_config().read().get_expiry_duration(&form.get_value(STS_DURATION_SECONDS)).map_err(|err| call.sts_fail(ERR_STS_INVALID_PARAMETER_VALUE, &err))?;
        ldap_claims(claims, &lookup_result, &ldap_username, expiry_dur);
        claims.populate_revoke_type(form);
        let mut cred = self.new_temp_cred(call, claims)?;
        // Set the parent of the temporary access key, this is useful in obtaining service accounts by this cred.
        cred.parent_user = lookup_result.norm_dn.clone();
        // Set this value to LDAP groups, LDAP user can be part of large number of groups
        cred.groups = group_dist_names;

        // Set the newly generated credentials, policyName is empty on purpose LDAP policies are applied automatically using
        // their ldapUser, ldapGroups mapping.
        let updated_at = self.store_temp_cred(call, &cred, "").await?;
        // Call hook for site replication.
        self.replicate_temp_cred(&call.ctx, &cred, "", updated_at).await;

        let mut ldap_identity_response = AssumeRoleWithLDAPResponse { result: LDAPIdentityResult { credentials: cred, ..Default::default() }, ..Default::default() };
        ldap_identity_response.response_metadata.request_id = call.request_id();
        call.ok_xml(encode_response(&ldap_identity_response))
    }

/// Checks that this user or their groups have a policy applied (unless an authorization plugin decides).
    pub(super) async fn check_ldap_policies(&self, call: &AdminCall, lookup: &xldap::DNSearchResult, group_dist_names: &[String]) -> std::result::Result<(), AdminErr> {
        let ldap_policies = self.app.iam.iam_sys.policy_db_get(&lookup.norm_dn, group_dist_names).await.map_err(|error| call.sts_fail(ERR_STS_INTERNAL_ERROR, &error))?;
        if ldap_policies.is_empty() && self.app.iam.authz_plugin().is_none() {
            let message = format!("expecting a policy to be set for user `{}` or one of their groups: `{}` - rejecting this request", lookup.actual_dn, group_dist_names.join("`,`"));
            return Err(call.sts_fail_msg(ERR_STS_INVALID_PARAMETER_VALUE, message));
        }
        Ok(())
    }
}

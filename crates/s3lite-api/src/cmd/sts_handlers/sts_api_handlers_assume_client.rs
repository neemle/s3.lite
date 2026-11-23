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
use crate::cmd::sts_handlers::constants::{AUD_CLAIM, CUSTOM_TOKEN_IDENTITY, ISS_CLAIM, STS_ACTION, STS_DURATION_SECONDS, STS_ROLE_ARN, STS_TOKEN};
use crate::cmd::sts_handlers::sts_claims::StsClaims;
use crate::cmd::sts_handlers::sts_api_handlers::StsAPIHandlers;
use crate::cmd::sts_handlers::stsldap_login::check_sts_action;
use crate::cmd::sts_handlers::expiry_custom::{cert_expiry, custom_token_claims, custom_token_expiry, sort_client_certs};

impl StsAPIHandlers {
/// The client certificate of the request: exactly one leaf certificate that is valid. We have to establish a TLS connection
    /// and the client must provide exactly one client certificate, otherwise we don't have a certificate to verify or the policy
    /// lookup would be ambiguous.
    pub(super) fn client_cert(&self, call: &AdminCall) -> std::result::Result<s3lite_tlskit::CertSummary, AdminErr> {
        let Some(tls) = &call.request.tls else {
            return Err(call.sts_fail_msg(ERR_STS_INSECURE_CONNECTION, "No TLS connection attempt"));
        };
        // A client may send a certificate chain such that we end up with multiple peer certificates. However, we can only
        // accept a single client certificate. Otherwise, the certificate to policy mapping would be ambiguous. We filter all CA
        // certificates and only check whether the client has sent exactly one (non-CA) leaf certificate.
        let mut certs = sort_client_certs(&tls.peer_certificates)
            .map_err(|limit| call.sts_fail_msg(ERR_STS_TOO_MANY_INTERMEDIATE_C_AS, format!("client certificate contains more than {limit} intermediate CAs")))?;
        if certs.leaves.is_empty() {
            return Err(call.sts_fail_msg(ERR_STS_MISSING_PARAMETER, "No client certificate provided"));
        }
        if certs.leaves.len() > 1 {
            return Err(call.sts_fail_msg(ERR_STS_INVALID_PARAMETER_VALUE, "More than one client certificate provided"));
        }
        let (leaf_der, certificate) = certs.leaves.remove(0);
        self.verify_client_cert(call, &leaf_der, &certs.intermediates, &certificate)?;
        Ok(certificate)
    }

/// Verifies that the client certificate has been issued by a trusted CA (unless the configuration skips that) and that it
    /// is valid for client authentication.
    pub(super) fn verify_client_cert(&self, call: &AdminCall, leaf_der: &[u8], intermediates: &[Vec<u8>], certificate: &s3lite_tlskit::CertSummary) -> std::result::Result<(), AdminErr> {
        if !self.app.iam.iam_sys.sts_tls_config().read().insecure_skip_verify {
            let roots = self.app.host_ports().tls.root_cas();
            let roots: &[Vec<u8>] = roots.as_deref().map(std::vec::Vec::as_slice).unwrap_or(&[]);
            return s3lite_tlskit::verify_client_chain(roots, leaf_der, intermediates).map_err(|error| call.sts_fail(ERR_STS_INVALID_CLIENT_CERTIFICATE, &error));
        }
        // Technically, there is no security argument for verifying the key usage when we don't verify that the certificate has
        // been issued by a trusted CA. Any client can create a certificate with arbitrary key usage settings.
        //
        // However, this check ensures that a certificate with an invalid key usage gets rejected even when we skip certificate
        // verification. This helps clients detect malformed certificates during testing instead of e.g. a self-signed
        // certificate that works while a comparable certificate issued by a trusted CA fails due to the s3.lite server being
        // less strict w.r.t. key usage verification.
        //
        // Basically, s3.lite is more consistent (from a client perspective) when we verify the key usage all the time.
        if !certificate.client_auth_usage {
            return Err(call.sts_fail_msg(ERR_STS_MISSING_PARAMETER, "certificate is not valid for client authentication"));
        }
        Ok(())
    }

// AssumeRoleWithCertificate implements user authentication with client certificates.
    // It verifies the client-provided X.509 certificate, maps the certificate to an S3 policy
    // and returns temp. S3 credentials to the client.
    //
    // API endpoint: https://s3.lite:9000?Action=AssumeRoleWithCertificate&Version=2011-06-15
    pub(crate) async fn assume_role_with_certificate(&self, mut call: AdminCall, claims: &mut StsClaims) -> AdminResult {
        let form = call.sts_read_form().await?;
        if !self.app.iam.iam_sys.initialized() {
            return Err(call.sts_fail(ERR_STSIAM_NOT_INITIALIZED, &anyhow::Error::new(IamError::IAMNotInitialized)));
        }
        if !self.app.iam.iam_sys.sts_tls_config().read().enabled {
            return Err(call.sts_fail_msg(ERR_STS_NOT_INITIALIZED, "STS API 'AssumeRoleWithCertificate' is disabled"));
        }
        let certificate = self.client_cert(&call)?;

        // We map the X.509 subject common name to the policy. So, a client with the common name "foo" will be associated with
        // the policy "foo". Other mapping functions - e.g. public-key hash based mapping - are possible but not implemented.
        // Group mapping is not possible with standard X.509 certificates.
        if certificate.subject_cn == "" {
            return Err(call.sts_fail_msg(ERR_STS_MISSING_PARAMETER, "certificate subject CN cannot be empty"));
        }
        let cred = self.cert_cred(&call, &form, &certificate, claims)?;
        let policy_name = certificate.subject_cn.clone();
        let updated_at = self.store_temp_cred(&call, &cred, &policy_name).await?;
        // Call hook for site replication.
        self.replicate_temp_cred(&call.ctx, &cred, &policy_name, updated_at).await;

        let mut response = AssumeRoleWithCertificateResponse::default();
        response.result.credentials = cred;
        response.metadata.request_id = call.request_id();
        call.ok_xml(encode_response(&response))
    }

/// The claims of the credentials of a client certificate and the credentials: they expire with the certificate at the
    /// latest, and their parent is the user of the subject of the certificate.
    pub(super) fn cert_cred(&self, call: &AdminCall, form: &url::Values, certificate: &s3lite_tlskit::CertSummary, claims: &mut StsClaims) -> std::result::Result<auth::Credentials, AdminErr> {
        let expiry_std = self.app.iam.iam_sys.sts_tls_config().read().get_expiry_duration(&form.get_value(STS_DURATION_SECONDS)).map_err(|error| call.sts_fail(ERR_STS_MISSING_PARAMETER, &error))?;
        let expiry = cert_expiry(chrono::Duration::from_std(expiry_std).unwrap_or_default(), certificate.not_after, Timestamp::now());

        // Associate any service accounts to the certificate CN
        let parent_user = "tls".to_string() + &get_key_separator() + &certificate.subject_cn;
        claims.insert(EXP_CLAIM.to_string(), serde_json::json!((utc_now() + expiry).timestamp()));
        claims.insert(SUB_CLAIM.to_string(), serde_json::json!(certificate.subject_cn));
        claims.insert(AUD_CLAIM.to_string(), serde_json::json!(certificate.subject_orgs));
        claims.insert(ISS_CLAIM.to_string(), serde_json::json!(certificate.issuer_cn));
        claims.insert(PARENT_CLAIM.to_string(), serde_json::json!(parent_user));
        claims.populate_revoke_type(form);

        let mut cred = self.new_temp_cred(call, claims)?;
        cred.parent_user = parent_user;
        Ok(cred)
    }
}

impl StsAPIHandlers {
// AssumeRoleWithCustomToken implements user authentication with custom tokens.
    // These tokens are opaque to s3.lite and are verified by a configured (external)
    // Identity Management Plugin.
    //
    // API endpoint: https://s3.lite:9000?Action=AssumeRoleWithCustomToken&Token=xxx
    pub async fn assume_role_with_custom_token(&self, mut call: AdminCall, claims: &mut StsClaims) -> AdminResult {
        let form = call.sts_read_form().await?;
        let (role_arn, res, requested) = self.authenticate_custom_token(&call, &form).await?;
        // If authentication failed, return the error message to the user.
        if let Some(failure) = res.failure.as_ref() {
            return Err(call.sts_fail_msg(ERR_STS_UPSTREAM_ERROR, &failure.reason));
        }
        // It is required that parent user be set.
        let Some(success) = res.success.as_ref().filter(|success| success.user != "") else {
            return Err(call.sts_fail_msg(ERR_STS_UPSTREAM_ERROR, "A valid user was not returned by the authenticator."));
        };

        let parent_user = "custom".to_string() + &get_key_separator() + &success.user;
        custom_token_claims(claims, success, &role_arn, &parent_user, custom_token_expiry(requested, success.max_validity_seconds));
        claims.populate_revoke_type(&form);

        let mut cred = self.new_temp_cred(&call, claims)?;
        cred.parent_user = parent_user.clone();
        let updated_at = self.store_temp_cred(&call, &cred, "").await?;
        // Call hook for site replication.
        self.replicate_temp_cred(&call.ctx, &cred, "", updated_at).await;

        let mut response = AssumeRoleWithCustomTokenResponse::default();
        response.result.credentials = cred;
        response.result.assumed_user = parent_user;
        response.metadata.request_id = call.request_id();
        call.ok_xml(encode_response(&response))
    }

/// Asks the authentication plugin about the token of the request: the role the token is for, what the plugin answers and
    /// the duration the request asks for.
    pub(super) async fn authenticate_custom_token(&self, call: &AdminCall, form: &url::Values) -> std::result::Result<(arn::ARN, idplugin::AuthNResponse, Option<i64>), AdminErr> {
        if !self.app.iam.iam_sys.initialized() {
            return Err(call.sts_fail(ERR_STSIAM_NOT_INITIALIZED, &anyhow::Error::new(IamError::IAMNotInitialized)));
        }
        let Some(authn) = self.app.iam.authn_plugin() else {
            return Err(call.sts_fail_msg(ERR_STS_NOT_INITIALIZED, "STS API 'AssumeRoleWithCustomToken' is disabled"));
        };
        check_sts_action(call, &form.get_value(STS_ACTION), &[CUSTOM_TOKEN_IDENTITY])?;
        let token = form.get_value(STS_TOKEN);
        if token == "" {
            return Err(call.sts_fail_msg(ERR_STS_INVALID_PARAMETER_VALUE, "Invalid empty `Token` parameter provided"));
        }
        let requested = Self::requested_duration(call, form)?;

        let role_arn_str = form.get_value(STS_ROLE_ARN);
        let (role_arn, _) = self.app.iam.iam_sys.get_role_policy(&role_arn_str).map_err(|err| call.sts_fail_msg(ERR_STS_INVALID_PARAMETER_VALUE, format!("Error processing parameter {STS_ROLE_ARN}: {err}")))?;
        // if authZ is not set - we expect the policyname to be present.
        self.role_policy(call, &role_arn_str).await?;

        let res = authn.authenticate(role_arn.clone(), &token).await.map_err(|err| call.sts_fail(ERR_STS_INVALID_PARAMETER_VALUE, &err))?;
        Ok((role_arn, res, requested))
    }

/// The duration the request asks for, if it asks for one.
    pub(super) fn requested_duration(call: &AdminCall, form: &url::Values) -> std::result::Result<Option<i64>, AdminErr> {
        let duration_param = form.get_value(STS_DURATION_SECONDS);
        if duration_param == "" {
            return Ok(None);
        }
        match duration_param.parse::<i64>() {
            Ok(seconds) => Ok(Some(seconds)),
            Err(_) => Err(call.sts_fail_msg(ERR_STS_INVALID_PARAMETER_VALUE, format!("Invalid requested duration: {duration_param}"))),
        }
    }
}

//! The credentials of a tier: what a request may change in the configuration of each kind of tier.
use s3lite_admin_types::{self as admin, TierConfig, TierCreds};
use crate::apply_new_credentials;

fn config(tier: admin::TierType) -> TierConfig {
    TierConfig {
        type_: tier,
        s3: Some(Default::default()),
        azure: Some(Default::default()),
        gcs: Some(Default::default()),
        srv: Some(Default::default()),
        ..Default::default()
    }
}

fn creds(access: &str, secret: &str) -> TierCreds {
    TierCreds { access_key: access.to_string(), secret_key: secret.to_string(), ..Default::default() }
}

#[test]
fn a_tier_without_the_section_of_its_kind_refuses_new_credentials() {
    for tier in [admin::S3, admin::AZURE, admin::GCS, admin::SRV] {
        let mut bare = TierConfig { type_: tier, ..Default::default() };
        let mut request = creds("a", "b");
        request.creds_json = b"{}".to_vec();
        assert!(apply_new_credentials(&mut bare, tier, &request).is_err(), "{tier:?}");
    }
}

#[test]
fn an_s3_tier_takes_the_parts_of_the_credentials_that_are_whole() {
    let mut tier = config(admin::S3);
    apply_new_credentials(&mut tier, admin::S3, &creds("access", "")).unwrap();
    assert!(tier.s3.as_ref().unwrap().access_key.is_empty(), "an access key without its secret is not taken");
    apply_new_credentials(&mut tier, admin::S3, &creds("access", "secret")).unwrap();
    assert_eq!((tier.s3.as_ref().unwrap().access_key.as_str(), tier.s3.as_ref().unwrap().secret_key.as_str()), ("access", "secret"));
    let role = TierCreds { aws_role: true, aws_role_arn: "arn".to_string(), ..Default::default() };
    apply_new_credentials(&mut tier, admin::S3, &role).unwrap();
    assert!(tier.s3.as_ref().unwrap().aws_role && tier.s3.as_ref().unwrap().aws_role_arn.is_empty(), "a role arn needs its token file");
    let token_only = TierCreds { aws_role_web_identity_token_file: "/token".to_string(), ..Default::default() };
    apply_new_credentials(&mut tier, admin::S3, &token_only).unwrap();
    assert!(tier.s3.as_ref().unwrap().aws_role_web_identity_token_file.is_empty(), "a token file needs its role arn");
    let web = TierCreds { aws_role_arn: "arn".to_string(), aws_role_web_identity_token_file: "/token".to_string(), ..Default::default() };
    apply_new_credentials(&mut tier, admin::S3, &web).unwrap();
    assert_eq!(tier.s3.as_ref().unwrap().aws_role_web_identity_token_file, "/token");
}

#[test]
fn an_azure_tier_takes_each_credential_that_the_request_names() {
    let mut tier = config(admin::AZURE);
    apply_new_credentials(&mut tier, admin::AZURE, &TierCreds::default()).unwrap();
    assert!(tier.azure.as_ref().unwrap().account_key.is_empty());
    let mut request = creds("", "account-key");
    request.az_sp = admin::ServicePrincipalAuth { tenant_id: "tenant".to_string(), client_id: "client".to_string(), client_secret: "client-secret".to_string() };
    apply_new_credentials(&mut tier, admin::AZURE, &request).unwrap();
    let azure = tier.azure.as_ref().unwrap();
    assert_eq!((azure.account_key.as_str(), azure.sp_auth.tenant_id.as_str(), azure.sp_auth.client_id.as_str(), azure.sp_auth.client_secret.as_str()), ("account-key", "tenant", "client", "client-secret"));
}

#[test]
fn a_gcs_or_server_tier_needs_its_credentials_whole_and_other_kinds_take_none() {
    let mut tier = config(admin::GCS);
    assert!(apply_new_credentials(&mut tier, admin::GCS, &TierCreds::default()).is_err(), "no credentials document");
    let document = TierCreds { creds_json: b"{\"k\":1}".to_vec(), ..Default::default() };
    apply_new_credentials(&mut tier, admin::GCS, &document).unwrap();
    assert!(!tier.gcs.as_ref().unwrap().creds.is_empty());
    let mut tier = config(admin::SRV);
    assert!(apply_new_credentials(&mut tier, admin::SRV, &creds("access", "")).is_err());
    apply_new_credentials(&mut tier, admin::SRV, &creds("access", "secret")).unwrap();
    assert_eq!(tier.srv.as_ref().unwrap().secret_key, "secret");
    apply_new_credentials(&mut tier, admin::TierType(0), &creds("access", "secret")).unwrap();
}

#[test]
fn strict_unit_gcs_credentials_are_encoded_as_url_safe_base64() {
    let mut tier = config(admin::GCS);
    let request = TierCreds { creds_json: vec![0xfb, 0xff], ..Default::default() };
    apply_new_credentials(&mut tier, admin::GCS, &request).unwrap();
    assert_eq!(tier.gcs.as_ref().unwrap().creds, "-_8=");
}

#[test]
fn strict_unit_partial_azure_credentials_preserve_fields_the_request_omits() {
    let mut tier = config(admin::AZURE);
    let azure = tier.azure.as_mut().unwrap();
    azure.account_key = "stored-key".to_string();
    azure.sp_auth = admin::ServicePrincipalAuth {
        tenant_id: "stored-tenant".to_string(),
        client_id: "stored-client".to_string(),
        client_secret: "stored-secret".to_string(),
    };

    let request = TierCreds {
        az_sp: admin::ServicePrincipalAuth { client_id: "replacement-client".to_string(), ..Default::default() },
        ..Default::default()
    };
    apply_new_credentials(&mut tier, admin::AZURE, &request).unwrap();

    let azure = tier.azure.as_ref().unwrap();
    assert_eq!(azure.account_key, "stored-key");
    assert_eq!(azure.sp_auth.tenant_id, "stored-tenant");
    assert_eq!(azure.sp_auth.client_id, "replacement-client");
    assert_eq!(azure.sp_auth.client_secret, "stored-secret");
}

#[test]
fn strict_unit_partial_server_credentials_leave_the_stored_pair_unchanged() {
    let mut tier = config(admin::SRV);
    tier.srv.as_mut().unwrap().access_key = "stored-access".to_string();
    tier.srv.as_mut().unwrap().secret_key = "stored-secret".to_string();

    for request in [creds("replacement-access", ""), creds("", "replacement-secret")] {
        assert!(apply_new_credentials(&mut tier, admin::SRV, &request).is_err());
        let srv = tier.srv.as_ref().unwrap();
        assert_eq!((srv.access_key.as_str(), srv.secret_key.as_str()), ("stored-access", "stored-secret"));
    }
}

#[test]
fn strict_unit_partial_s3_credentials_preserve_the_existing_pair_and_role() {
    let mut tier = config(admin::S3);
    let s3 = tier.s3.as_mut().unwrap();
    s3.access_key = "stored-access".to_string();
    s3.secret_key = "stored-secret".to_string();
    s3.aws_role = true;

    for request in [creds("replacement-access", ""), creds("", "replacement-secret")] {
        apply_new_credentials(&mut tier, admin::S3, &request).unwrap();
        let s3 = tier.s3.as_ref().unwrap();
        assert_eq!((s3.access_key.as_str(), s3.secret_key.as_str()), ("stored-access", "stored-secret"));
        assert!(s3.aws_role, "omitted role setting remains configured");
    }
}

//! How an error of the admin API is answered: the typed errors with their own answer, the known values with a fixed
//! answer, the write-quorum answer, and the context the export and import errors name.
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::TierConfigError;
use crate::prelude::*;
use s3lite_services::internal::config;
use s3lite_services::kes_client::kes;
use s3lite_services::pkg::policy;

fn answer(error: Error) -> APIError {
    to_admin_api_err(&Ctx::background(), &error)
}

#[test]
fn errors_with_their_own_answer_keep_it() {
    let malformed = answer(policy::errorf("bad policy"));
    assert_eq!((malformed.code.as_str(), malformed.http_status_code), ("XS3liteMalformedIAMPolicy", 400));
    assert!(malformed.description.contains("bad policy"));

    let not_found = answer(Error::new(config::ErrConfigNotFound { err_config_generic: config::ErrConfigGeneric { msg: "no such key".into() } }));
    assert_eq!((not_found.code.as_str(), not_found.http_status_code, not_found.description.as_str()), ("XS3liteConfigNotFoundError", 404, "no such key"));

    let generic = answer(Error::new(config::ErrConfigGeneric { msg: "broken value".into() }));
    assert_eq!((generic.code.as_str(), generic.http_status_code, generic.description.as_str()), ("XS3liteConfigError", 400, "broken value"));

    let admin = answer(Error::new(AdminError { code: "MyCode".into(), message: "my message".into(), status_code: 418 }));
    assert_eq!((admin.code.as_str(), admin.http_status_code, admin.description.as_str()), ("MyCode", 418, "my message"));

    let decommission = answer(Error::new(DecomError { err: "pool is busy".into() }));
    assert_eq!((decommission.code.as_str(), decommission.http_status_code, decommission.description.as_str()), ("XS3liteDecommissionNotAllowed", 400, "pool is busy"));

    let site = answer(Error::new(SRError { cause: std::sync::Arc::new(anyhow!("peer said no")), code: ERR_ACCESS_DENIED }));
    assert_eq!(site.code, "AccessDenied");
}

#[test]
fn known_error_values_have_a_fixed_code_and_status() {
    let rows: Vec<(Error, &str, i32)> = vec![
        (IamError::TooManyPolicies.into(), "XS3liteAdminInvalidRequest", 400),
        (PoolOpError::DecommissionAlreadyRunning.into(), "XS3liteDecommissionNotAllowed", 400),
        (PoolOpError::DecommissionComplete.into(), "XS3liteDecommissionNotAllowed", 400),
        (PoolOpError::DecommissionRebalanceAlreadyRunning.into(), "XS3liteDecommissionNotAllowed", 400),
        (PoolOpError::RebalanceDecommissionAlreadyRunning.into(), "XS3liteRebalanceNotAllowed", 400),
        (ConfigError::NotFound.into(), "XS3liteConfigError", 404),
        (IamError::IAMActionNotAllowed.into(), "XS3liteIAMActionNotAllowed", 403),
        (IamError::IAMServiceAccountNotAllowed.into(), "XS3liteIAMServiceAccountNotAllowed", 400),
        (IamError::IAMNotInitialized.into(), "XS3liteIAMNotInitialized", 503),
        (IamError::PolicyInUse.into(), "XS3liteIAMPolicyInUse", 400),
        (IamError::SessionPolicyTooLarge.into(), "XS3liteIAMServiceAccountSessionPolicyTooLarge", 400),
        (kes::ERR_KEY_EXISTS.clone().into(), "XS3liteKMSKeyExists", 409),
        (TierConfigError::NameEmpty.into(), "XS3liteAdminTierNameEmpty", 400),
        (TierConfigError::InvalidConfig.into(), "XS3liteAdminTierInvalidConfig", 400),
        (TierConfigError::InvalidConfigVersion.into(), "XS3liteAdminTierInvalidConfigVersion", 400),
        (TierConfigError::TypeUnsupported.into(), "XS3liteAdminTierTypeUnsupported", 400),
        (Error::new(TierPermErr { op: TIER_PUT, err: anyhow!("denied") }), "XS3liteAdminTierInsufficientPermissions", 400),
        (Error::new(ERR_TIER_INVALID_CONFIG.clone()), "XS3liteAdminTierInvalidConfig", 400),
    ];
    for (index, (error, code, status)) in rows.into_iter().enumerate() {
        let described = answer(error);
        assert_eq!((described.code.as_str(), described.http_status_code), (code, status), "row {index}");
    }
    assert_eq!(answer(IamError::PolicyInUse.into()).description, "The policy cannot be removed, as it is in use");
    assert_eq!(answer(IamError::TooManyPolicies.into()).description, IamError::TooManyPolicies.to_string(), "the message of the error is the description");
}

#[test]
fn a_lost_write_quorum_is_a_configuration_quorum_error_and_other_errors_map_like_s3_errors() {
    let ctx = Ctx::background();
    assert_eq!(to_admin_api_err_code(&ctx, &ErasureError::WriteQuorum.into()), ERR_ADMIN_CONFIG_NO_QUORUM);
    assert_eq!(to_admin_api_err_code(&ctx, &IamError::NoSuchUser.into()), ERR_ADMIN_NO_SUCH_USER);
    assert_eq!(answer(ErasureError::WriteQuorum.into()).code, "XS3liteAdminConfigNoQuorum");
    assert_eq!(answer(anyhow!("unknown")).code, "InternalError");
}

#[test]
fn export_and_import_errors_name_the_file_and_the_entity() {
    let ctx = Ctx::background();
    assert!(export_error(&ctx, "disk full", "iam.json", "").description.contains("error exporting iam.json with: disk full"));
    assert!(export_error(&ctx, "disk full", "iam.json", "users").description.contains("error exporting users from iam.json with: disk full"));
    assert!(import_error(&ctx, "bad json", "iam.json", "").description.contains("error importing iam.json with: bad json"));
    assert!(import_error(&ctx, "bad json", "iam.json", "users").description.contains("error importing users from iam.json with: bad json"));
    let described = import_error_with_api_err(&ctx, ERR_ACCESS_DENIED, "bad json", "iam.json", "");
    assert_eq!(described.code, "AccessDenied");
    assert!(described.description.contains("error importing iam.json with: bad json"));
    let described = import_error_with_api_err(&ctx, ERR_ACCESS_DENIED, "bad json", "iam.json", "users");
    assert!(described.description.contains("error importing users from iam.json with: bad json"));
}

#[test]
fn a_list_of_admin_actions_is_built_from_one_action_or_an_array() {
    assert_eq!(policy::SERVER_INFO_ADMIN_ACTION.into_actions().len(), 1);
    assert_eq!([policy::SERVER_INFO_ADMIN_ACTION, policy::HEAL_ADMIN_ACTION, policy::TOP_LOCKS_ADMIN_ACTION].into_actions().len(), 3);
}

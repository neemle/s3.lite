//! The answer the admin API gives for an error of the node: the typed errors that carry their own answer, the known
//! error values with their code and http status, and the write that lost the quorum becoming the admin config error.
//! No server and no peer is involved: the errors are built here and answered as the admin API answers them.

use super::*;
use anyhow::anyhow;
use s3lite_ports::cmd::{TierPermErr, TIER_GET};
use s3lite_types::reloc::usage::ERR_TIER_INVALID_CONFIG;

/// The answer the admin API gives for one error of the node.
fn answer(err: &Error) -> APIError {
    to_admin_api_err(&Ctx::default(), err)
}

#[test]
fn a_known_error_value_answers_with_its_code_and_status_and_the_text_of_the_error() {
    let cases: Vec<(Error, &str, i32)> = vec![
        (anyhow::Error::new(IamError::TooManyPolicies), "XS3liteAdminInvalidRequest", 400),
        (anyhow::Error::new(PoolOpError::DecommissionAlreadyRunning), "XS3liteDecommissionNotAllowed", 400),
        (anyhow::Error::new(PoolOpError::DecommissionComplete), "XS3liteDecommissionNotAllowed", 400),
        (anyhow::Error::new(PoolOpError::DecommissionRebalanceAlreadyRunning), "XS3liteDecommissionNotAllowed", 400),
        (anyhow::Error::new(PoolOpError::RebalanceDecommissionAlreadyRunning), "XS3liteRebalanceNotAllowed", 400),
        (anyhow::Error::new(ConfigError::NotFound), "XS3liteConfigError", 404),
        (anyhow::Error::new(IamError::IAMActionNotAllowed), "XS3liteIAMActionNotAllowed", 403),
        (anyhow::Error::new(IamError::IAMServiceAccountNotAllowed), "XS3liteIAMServiceAccountNotAllowed", 400),
        (anyhow::Error::new(IamError::IAMNotInitialized), "XS3liteIAMNotInitialized", 503),
        (anyhow::Error::new(IamError::SessionPolicyTooLarge), "XS3liteIAMServiceAccountSessionPolicyTooLarge", 400),
        (anyhow::Error::new(kes::ERR_KEY_EXISTS.clone()), "XS3liteKMSKeyExists", 409),
        (anyhow::Error::new(admin_types::TierConfigError::NameEmpty), "XS3liteAdminTierNameEmpty", 400),
        (anyhow::Error::new(admin_types::TierConfigError::InvalidConfig), "XS3liteAdminTierInvalidConfig", 400),
        (anyhow::Error::new(admin_types::TierConfigError::InvalidConfigVersion), "XS3liteAdminTierInvalidConfigVersion", 400),
        (anyhow::Error::new(admin_types::TierConfigError::TypeUnsupported), "XS3liteAdminTierTypeUnsupported", 400),
        (anyhow::Error::new(TierPermErr { op: TIER_GET, err: anyhow!("the tier is not writable") }), "XS3liteAdminTierInsufficientPermissions", 400),
    ];
    for (err, code, status) in cases {
        let reply = answer(&err);
        assert_eq!((reply.code.as_str(), reply.http_status_code), (code, status), "the known value {code} answers with the status {status}");
        assert_eq!(reply.description, err.to_string(), "a known value without a fixed text answers with the text of the error itself");
    }
}

#[test]
fn a_known_value_with_a_fixed_text_answers_with_that_text_and_not_with_the_error() {
    let err = anyhow::Error::new(IamError::PolicyInUse);
    let reply = answer(&err);
    assert_eq!((reply.code.as_str(), reply.http_status_code), ("XS3liteIAMPolicyInUse", 400));
    assert_eq!(reply.description, "The policy cannot be removed, as it is in use", "the reason of this refusal is the same for every policy in use");
}

#[test]
fn a_typed_error_answers_with_the_answer_it_carries_itself() {
    let missing = anyhow::Error::new(config::ErrConfigNotFound { err_config_generic: config::ErrConfigGeneric { msg: "no notification config".to_string() } });
    let reply = answer(&missing);
    assert_eq!((reply.code.as_str(), reply.http_status_code), ("XS3liteConfigNotFoundError", 404), "a configuration that is not stored is answered as missing");
    assert!(reply.description.contains("no notification config"), "the missing configuration names what was looked for: {}", reply.description);

    let broken = anyhow::Error::new(config::ErrConfigGeneric { msg: "the region is not a name".to_string() });
    let reply = answer(&broken);
    assert_eq!((reply.code.as_str(), reply.http_status_code), ("XS3liteConfigError", 400));
    assert!(reply.description.contains("the region is not a name"), "a broken configuration carries its own complaint: {}", reply.description);

    let refused = anyhow::Error::new(AdminError { code: "XS3liteAdminListAccessKeysUnsupportedBackend".to_string(), message: "the backend cannot list access keys".to_string(), status_code: 501 });
    let reply = answer(&refused);
    assert_eq!((reply.code.as_str(), reply.http_status_code), ("XS3liteAdminListAccessKeysUnsupportedBackend", 501), "an admin error answers with the code and the status it was built with");
    assert_eq!(reply.description, "the backend cannot list access keys");

    let decommission = anyhow::Error::new(DecomError { err: "this pool is the last one".to_string() });
    let reply = answer(&decommission);
    assert_eq!((reply.code.as_str(), reply.http_status_code), ("XS3liteDecommissionNotAllowed", 400));
    assert_eq!(reply.description, "this pool is the last one", "the reason the pool gives for refusing becomes the description of the answer");
}

#[test]
fn the_error_of_a_site_replication_call_answers_with_the_code_of_its_own_table() {
    let peer = anyhow::Error::new(SRError { cause: std::sync::Arc::new(anyhow!("the peer is not a member of the site")), code: s3lite_types::reloc::api_errors::ERR_SITE_REPLICATION_INVALID_REQUEST });
    let reply = answer(&peer);
    assert_eq!((reply.code.as_str(), reply.http_status_code), ("XS3liteSiteReplicationInvalidRequest", 400), "a wrong site replication request is refused to the peer with the code of the table");
    assert!(reply.description.contains(&peer.to_string()), "the cause the peer is told about travels in the description: {}", reply.description);
}

#[test]
fn an_error_that_is_neither_typed_nor_known_answers_as_a_failure_of_the_admin_api() {
    let reply = answer(&anyhow!("the disk vanished during the call"));
    assert_eq!(reply.http_status_code, 500, "an error the admin API does not know is its own failure");
    assert!(reply.description.contains("the disk vanished during the call"), "the text of the error is still reported to the caller: {}", reply.description);
}

#[test]
fn a_write_that_did_not_reach_the_quorum_is_the_admin_config_quorum_error() {
    let quorum = anyhow::Error::new(ErasureError::WriteQuorum);
    assert_eq!(to_admin_api_err_code(&Ctx::default(), &quorum), ERR_ADMIN_CONFIG_NO_QUORUM, "a config write that lost the quorum is reported as the admin config quorum error");
    assert_ne!(to_admin_api_err_code(&Ctx::default(), &anyhow!("something else entirely")), ERR_ADMIN_CONFIG_NO_QUORUM, "any other error keeps the code the s3 api gives it");
}

#[test]
fn the_error_of_a_tier_with_a_broken_configuration_carries_its_own_admin_answer() {
    let broken_tier = anyhow::Error::new((*ERR_TIER_INVALID_CONFIG).clone());
    let reply = answer(&broken_tier);
    assert_eq!((reply.code.as_str(), reply.http_status_code), ("XS3liteAdminTierInvalidConfig", 400), "the sentinel of a broken tier answers with the code and the status it was built with");
    assert_eq!(reply.description, ERR_TIER_INVALID_CONFIG.message, "the answer of the tier is the message the sentinel carries");
}

#[test]
fn a_policy_the_parser_refused_answers_as_a_malformed_policy() {
    let broken = policy::errorf("the policy has no version");
    let reply = answer(&broken);
    assert_eq!((reply.code.as_str(), reply.http_status_code), ("XS3liteMalformedIAMPolicy", 400), "a policy that does not parse is refused as malformed");
    assert_eq!(reply.description, "the policy has no version", "the complaint of the policy parser is told to the caller as it is");
}

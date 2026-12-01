use super::{Config, DUMMY_ROLE_ARN, ProviderCfg};

#[test]
fn providers_register_either_a_role_policy_or_the_single_claim_source() {
    let mut config = Config::without_providers(reqwest::Client::default(), None);
    let mut missing = ProviderCfg::default();
    let error = config.assign_role(&mut missing, "eu-test-1").unwrap_err();
    assert!(
        error
            .to_string()
            .contains("A role policy or claim name must be specified")
    );

    let mut claim = ProviderCfg {
        claim_name: "policy".into(),
        claim_prefix: "s3:".into(),
        ..Default::default()
    };
    config.assign_role(&mut claim, "eu-test-1").unwrap();
    assert_eq!(config.add_provider("claim", claim).unwrap(), *DUMMY_ROLE_ARN);
    assert_eq!(config.get_iam_policy_claim_name(), "s3:policy");

    let extra = ProviderCfg {
        claim_name: "other".into(),
        ..Default::default()
    };
    assert!(config.add_provider("extra", extra).is_err());
    assert!(!config.provider_cfgs.contains_key("extra"));

    let mut role = ProviderCfg {
        role_policy: "readwrite".into(),
        client_id: "backup".into(),
        ..Default::default()
    };
    config.assign_role(&mut role, "eu-test-1").unwrap();
    let arn = config.add_provider("role", role).unwrap();
    assert_eq!(config.get_role_info().unwrap()[&arn], "readwrite");
    assert_eq!(config.provider_cfgs["role"].get_role_arn(), arn.string());
    assert_eq!(config.provider_cfgs["claim"].get_role_arn(), "");
}

#[test]
fn settings_describe_each_provider_without_exposing_its_client_secret() {
    let mut config = Config::without_providers(reqwest::Client::default(), None);
    let claim = ProviderCfg {
        claim_name: "bucket_policy".into(),
        client_id: "backup".into(),
        client_secret: "example-claim-secret".into(),
        user_readable_claim: "display_name".into(),
        ..Default::default()
    };
    config.add_provider("default", claim).unwrap();
    assert_eq!(config.get_user_id_claim("default"), "sub");
    assert_eq!(config.get_user_readable_claim("default"), "display_name");
    assert_eq!(config.get_user_id_claim("absent"), "");
    assert_eq!(config.get_settings(), Default::default());

    let mut role = ProviderCfg {
        role_policy: "readonly".into(),
        client_id: "analytics".into(),
        client_secret: "example-role-secret".into(),
        user_id_claim: "staff_id".into(),
        ..Default::default()
    };
    config.assign_role(&mut role, "eu-test-1").unwrap();
    let arn = config.add_provider("analytics", role).unwrap();
    config.enabled = true;
    let copy = config.duplicate();
    assert_eq!(copy.get_user_id_claim("analytics"), "staff_id");
    assert!(!copy.provider_enabled());
    let settings = copy.get_settings();
    assert_eq!(copy.get_iam_policy_claim_name(), "bucket_policy");
    assert_eq!(settings.claim_provider.client_id, "backup");
    assert_eq!(
        settings.claim_provider.hashed_client_secret,
        "c16eOPwJJigQYYko6E2QmgvQBDsDiE1J_-eMtedx8j4"
    );
    let roles = settings.roles.unwrap();
    let role = &roles[&arn.string()];
    assert_eq!(role.client_id, "analytics");
    assert_eq!(role.role_policy, "readonly");
    assert_eq!(role.hashed_client_secret, "MJ-2Jps5tHztkXFwWz7sBpBwVr3rdYJI2TpC4eXggl0");
}

#[tokio::test]
async fn lookup_without_a_vendor_directory_keeps_the_user_enabled() {
    let mut config = Config::without_providers(reqwest::Client::default(), None);
    let claim = ProviderCfg {
        claim_name: "policy".into(),
        ..Default::default()
    };
    config.add_provider("claim", claim).unwrap();
    for role in [DUMMY_ROLE_ARN.string(), "unconfigured-role".into()] {
        let result = config.lookup_user(&role, "sample-user").await.unwrap();
        assert_eq!(result.id, "sample-user");
        assert!(result.enabled);
    }
}

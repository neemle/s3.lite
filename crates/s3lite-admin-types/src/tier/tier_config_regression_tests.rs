use super::{AZURE, TIER_CONFIG_VER, TierAzure, TierConfig};
use crate::ServicePrincipalAuth;

#[test]
fn a_listed_azure_tier_redacts_the_service_principal_secret() {
    const SECRET: &str = "test-azure-sp-credential";
    let configured = TierConfig {
        version: TIER_CONFIG_VER.into(),
        type_: AZURE,
        name: "ARCHIVE".into(),
        azure: Some(TierAzure {
            endpoint: "https://archive.blob.core.windows.net".into(),
            bucket: "cold".into(),
            sp_auth: ServicePrincipalAuth {
                tenant_id: "example-tenant".into(),
                client_id: "example-client".into(),
                client_secret: SECRET.into(),
            },
            ..Default::default()
        }),
        ..Default::default()
    };
    let rendered = serde_json::to_value(configured.duplicate()).unwrap();
    let principal = &rendered["Azure"]["SPAuth"];
    assert!(
        principal["ClientSecret"].as_str() == Some("REDACTED"),
        "tier listing must redact the Azure service principal secret"
    );
    assert_eq!(principal["TenantID"], "example-tenant");
    assert_eq!(principal["ClientID"], "example-client");
    assert!(configured.azure.unwrap().sp_auth.client_secret == SECRET);
}

#[test]
fn an_account_key_tier_keeps_service_principal_auth_unconfigured_in_the_listing() {
    let configured = TierConfig {
        version: TIER_CONFIG_VER.into(),
        type_: AZURE,
        name: "ARCHIVE".into(),
        azure: Some(TierAzure {
            account_key: "test-azure-account-key".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let azure = configured.duplicate().azure.unwrap();
    assert_eq!(azure.account_key, "REDACTED");
    assert!(!azure.is_sp_enabled());
}

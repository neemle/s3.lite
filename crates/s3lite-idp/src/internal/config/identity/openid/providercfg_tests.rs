use super::{ProviderCfg, VENDOR};
use crate::internal::config::endpoint::tests::{interrupted_reply, reply, with_http};

#[test]
fn unsupported_vendor_error_names_the_configured_vendor() {
    let mut provider = ProviderCfg::default();
    let settings = |key: &str| {
        assert_eq!(key, VENDOR);
        String::from("okta")
    };

    let error = provider
        .initialize_provider(&settings, &reqwest::Client::new())
        .unwrap_err();

    assert_eq!(error.to_string(), "Unsupported vendor okta");
}

#[tokio::test]
async fn userinfo_keeps_a_status_or_body_error_and_claim_providers_have_no_role_arn() {
    let mut provider = ProviderCfg::default();
    provider.discovery_doc.user_info_endpoint = "https://issuer.example/userinfo".into();
    assert!(provider.get_role_arn().is_empty());
    let client = reqwest::Client::new();

    let unavailable = with_http(|_| async { Ok(reply(503, "")) }, provider.user_info("session", &client)).await.unwrap_err();
    assert_eq!(unavailable.to_string(), "503 Service Unavailable");
    let interrupted = with_http(|_| async { Ok(interrupted_reply()) }, provider.user_info("session", &client)).await.unwrap_err();
    assert!(interrupted.downcast_ref::<reqwest::Error>().is_some());
    let send_error = with_http(|_| async { Err(anyhow::anyhow!("userinfo unreachable")) }, provider.user_info("session", &client)).await.unwrap_err();
    assert_eq!(send_error.to_string(), "userinfo unreachable");
}

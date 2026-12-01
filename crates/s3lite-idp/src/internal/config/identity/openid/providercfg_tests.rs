use super::{ProviderCfg, VENDOR};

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

use super::{fetch_http_constituent_parts, get_env_value_from_http, get_env_value_with};

#[test]
fn a_remote_configuration_path_keeps_its_host_port_and_at_sign() {
    let endpoint = "http://settings.example:8080/config/@group";
    let parsed = url::Url::parse(endpoint).unwrap();
    let (username, password, address) = fetch_http_constituent_parts(&parsed);

    assert!(username.is_empty());
    assert!(password.is_empty());
    assert_eq!(address, endpoint);
}

#[test]
fn remote_configuration_credentials_leave_the_request_endpoint_unchanged() {
    let parsed = url::Url::parse("https://reader:p%40ss@settings.example:8443/config/@group").unwrap();
    assert_eq!(
        fetch_http_constituent_parts(&parsed),
        ("reader".into(), "p%40ss".into(), "https://settings.example:8443/config/@group".into())
    );
}

#[test]
fn malformed_remote_configuration_endpoints_keep_credentials_out_of_errors() {
    let error = get_env_value_from_http(
        "env+tls://reader:example-password@[invalid/config",
        "S3LITE_DNS_WEBHOOK_ENDPOINT",
    )
    .unwrap_err();

    assert_eq!(error.to_string(), "parse environment endpoint: invalid IPv6 address");
}

#[test]
fn the_remote_configuration_key_preserves_existing_query_parameters() {
    let (value, _, _) = get_env_value_with(
        "env+tls://settings.example/vars?tenant=reports#configuration",
        "S3LITE_REGION",
        &|request_url, _, _| {
            assert_eq!(request_url, "https://settings.example/vars?tenant=reports&key=S3LITE_REGION");
            Ok("eu-west-1".into())
        },
    )
    .unwrap();

    assert_eq!(value, "eu-west-1");
}

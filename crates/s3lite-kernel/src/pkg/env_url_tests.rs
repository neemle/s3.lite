use super::fetch_http_constituent_parts;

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

use super::*;

#[test]
fn an_outbound_request_keeps_the_configured_transport_or_uses_the_shared_default() {
    let configured: Arc<dyn xhttp::RoundTripper> = Arc::new(xhttp::Transport::default());
    assert!(Arc::ptr_eq(&transport_or_default(Some(configured.clone())), &configured));
    assert!(Arc::ptr_eq(&transport_or_default(None), &xhttp::DEFAULT_TRANSPORT));
}

#[test]
fn several_disks_on_each_host_contribute_one_node_to_cluster_size() {
    use s3lite_types::cmd::endpoint::{EndpointServerPools, Endpoints, PoolEndpoints, new_endpoint};
    let app = AppState::new();
    let endpoints = [
        "http://east.example.test:9000/volumes/one",
        "http://east.example.test:9000/volumes/two",
        "http://west.example.test:9000/volumes/one",
    ].map(|address| new_endpoint(address).unwrap());
    *app.cells.rt.endpoints.write() = EndpointServerPools(vec![PoolEndpoints {
        endpoints: Endpoints(Vec::from(endpoints)),
        ..Default::default()
    }]);
    assert_eq!(total_node_count(app.host_ports()), 2);
}

const CERT_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../s3lite-http/tests/fixtures/reference_tls/valid.crt"
);
const KEY_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../s3lite-http/tests/fixtures/reference_tls/valid.key"
);

#[tokio::test]
async fn client_certificate_loading_attaches_the_chain_and_rejects_missing_files() {
    let app = AppState::new();
    let host = app.host_ports();
    let transport = new_http_transport_with_client_certs(host, CERT_PATH, KEY_PATH).await;
    let lookup = transport.tls_client_config.as_ref().unwrap().get_client_certificate.as_ref().unwrap();
    let loaded = lookup().expect("the client certificate is installed");
    let expected =
        s3lite_tlskit::TlsCertificate::from_pem(&std::fs::read(CERT_PATH).unwrap(), &std::fs::read(KEY_PATH).unwrap())
            .unwrap();
    assert_eq!(loaded.certificate, expected.certificate);
    assert!(loaded.private_key.is_some());
    let missing = format!("{KEY_PATH}.missing");
    for (cert, key) in [("", ""), (CERT_PATH, ""), (CERT_PATH, missing.as_str())] {
        let transport = new_http_transport_with_client_certs(host, cert, key).await;
        assert_eq!(transport.response_header_timeout, Duration::from_secs(60));
        assert!(transport.tls_client_config.as_ref().unwrap().get_client_certificate.is_none());
    }
}

#[test]
fn server_tls_requires_a_certificate_resolver_and_enables_both_http_versions() {
    assert!(new_tls_config(None).is_none());
    let certificate = Arc::new(
        s3lite_tlskit::TlsCertificate::from_pem(&std::fs::read(CERT_PATH).unwrap(), &std::fs::read(KEY_PATH).unwrap())
            .unwrap(),
    );
    let resolver = {
        let certificate = certificate.clone();
        Arc::new(move |_: &s3lite_tlskit::ClientHelloInfo| Ok(certificate.clone()))
    };
    let tls = new_tls_config(Some(resolver)).unwrap();
    assert_eq!(tls.min_version, TlsVersion::Tls12);
    assert_eq!(tls.alpn_protocols, ["http/1.1", "h2"]);
    assert!(tls.get_certificate.is_some());
}

#[test]
fn outbound_transports_keep_the_response_deadline_and_remote_verification_policy() {
    let app = AppState::new();
    let runtime = app.host_ports();
    let timeout = Duration::from_secs(15);
    let bounded = new_http_transport_with_timeout(runtime, timeout);
    assert_eq!(bounded.response_header_timeout, timeout);
    assert!(!bounded.force_attempt_http2);

    let secure = new_remote_target_http_transport(runtime, false)();
    assert!(!secure.tls_client_config.as_ref().unwrap().insecure_skip_verify);
    let insecure = new_remote_target_http_transport(runtime, true)();
    assert!(insecure.tls_client_config.as_ref().unwrap().insecure_skip_verify);
}

#[test]
fn tls_identity_requests_client_certificates_and_respects_the_compatibility_setting() {
    use s3lite_kernel::pkg::envname::{drop_override, override_var};

    let _restore = scopeguard::guard([xtls::ENV_IDENTITY_TLS_ENABLED, api::ENV_API_SECURE_CIPHERS], |keys| {
        keys.into_iter().for_each(drop_override);
    });
    override_var(xtls::ENV_IDENTITY_TLS_ENABLED, Some(config::ENABLE_ON));
    override_var(api::ENV_API_SECURE_CIPHERS, Some(config::ENABLE_OFF));
    let cert = Arc::new(
        s3lite_tlskit::TlsCertificate::from_pem(&std::fs::read(CERT_PATH).unwrap(), &std::fs::read(KEY_PATH).unwrap())
            .unwrap(),
    );
    let resolver = Arc::new(move |_: &s3lite_tlskit::ClientHelloInfo| Ok(cert.clone()));
    let config = new_tls_config(Some(resolver.clone())).unwrap();
    assert!(matches!(config.client_auth, ClientAuth::Request));
    assert_eq!(config.cipher_suites, crypto::tls_ciphers_backward_compatible());

    override_var(xtls::ENV_IDENTITY_TLS_ENABLED, Some(config::ENABLE_OFF));
    override_var(api::ENV_API_SECURE_CIPHERS, Some(config::ENABLE_ON));
    let secure = new_tls_config(Some(resolver)).unwrap();
    assert_eq!(secure.client_auth, ClientAuth::None);
    assert_eq!(secure.cipher_suites, crypto::tls_ciphers());
}

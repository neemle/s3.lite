use super::*;
use rustls::internal::msgs::codec::{Codec, Reader};

const CA_PEM: &[u8] = include_bytes!("../../tests/fixtures/reference_tls/ca1.pem");
const CLIENT_CERT: &[u8] = include_bytes!("../../tests/fixtures/reference_tls/valid.crt");
const CLIENT_KEY: &[u8] = include_bytes!("../../tests/fixtures/reference_tls/valid.key");
const OTHER_KEY: &[u8] = include_bytes!("../../tests/fixtures/reference_tls/ca2leaf.key");

fn settings(client_cert_file: &str, client_key_file: &str) -> TlsSettings {
    TlsSettings {
        skip_verify: false,
        root_cas_pem: Some(CA_PEM.to_vec()),
        client_cert_file: client_cert_file.into(),
        client_key_file: client_key_file.into(),
    }
}

fn read_fixture(path: &str) -> std::io::Result<Vec<u8>> {
    let bytes = match path {
        "client.crt" => CLIENT_CERT,
        "client.key" => CLIENT_KEY,
        "other.key" => OTHER_KEY,
        "ca.pem" => CA_PEM,
        "absent.pem" => return Err(std::io::Error::other("client fixture is absent")),
        _ => panic!("unexpected identity file read: {path}"),
    };
    Ok(bytes.to_vec())
}

fn native_roots() -> rustls_native_certs::CertificateResult {
    let mut result = rustls_native_certs::CertificateResult::default();
    result.certs.push(CertificateDer::from_pem_slice(CA_PEM).unwrap());
    result.certs.push(CertificateDer::from(vec![0]));
    result
}

fn no_native_roots() -> rustls_native_certs::CertificateResult {
    panic!("this configuration does not need native roots")
}

fn fixture_config(settings: &TlsSettings) -> Result<Arc<ClientConfig>> {
    client_config_with(
        settings,
        Arc::new(aws_lc_rs::default_provider()),
        read_fixture,
        no_native_roots,
    )
}

fn error_text(result: Result<Arc<ClientConfig>>) -> String {
    match result {
        Err(KafkaError::Tls(message)) => message,
        _ => panic!("expected a TLS error"),
    }
}

#[test]
fn the_system_roots_are_used_without_a_ca_bundle() {
    let store = root_store(&None, native_roots);
    assert_eq!(store.len(), 1, "only the parseable native certificate is trusted");
    assert!(
        !client_config_with(
            &TlsSettings::default(),
            Arc::new(aws_lc_rs::default_provider()),
            read_fixture,
            native_roots
        )
        .unwrap()
        .client_auth_cert_resolver
        .has_certs()
    );
}

#[test]
fn a_ca_bundle_replaces_the_system_roots() {
    let settings = settings("", "");
    assert_eq!(root_store(&settings.root_cas_pem, no_native_roots).len(), 1);
    assert!(!client_config(&settings).unwrap().client_auth_cert_resolver.has_certs());
}

#[test]
fn a_provider_without_cipher_suites_is_an_error() {
    let provider = Arc::new(CryptoProvider {
        cipher_suites: Vec::new(),
        ..aws_lc_rs::default_provider()
    });
    let result = client_config_with(&TlsSettings::default(), provider, read_fixture, no_native_roots);
    assert!(error_text(result).contains("no usable cipher suites"));
}

#[test]
fn skipping_the_verification_still_takes_the_client_certificate() {
    let settings = TlsSettings {
        skip_verify: true,
        root_cas_pem: None,
        ..settings("client.crt", "client.key")
    };
    assert!(fixture_config(&settings).unwrap().client_auth_cert_resolver.has_certs());
}

#[test]
fn a_client_certificate_needs_both_files() {
    for settings in [settings("unread.crt", ""), settings("", "unread.key")] {
        assert!(!fixture_config(&settings).unwrap().client_auth_cert_resolver.has_certs());
    }
    assert!(
        fixture_config(&settings("client.crt", "client.key"))
            .unwrap()
            .client_auth_cert_resolver
            .has_certs()
    );
}

#[test]
fn a_missing_client_file_is_a_tls_error() {
    for settings in [
        settings("absent.pem", "unread.key"),
        settings("client.crt", "absent.pem"),
    ] {
        assert_eq!(error_text(fixture_config(&settings)), "client fixture is absent");
    }
}

#[test]
fn a_client_key_file_without_a_key_names_the_file() {
    let error = error_text(fixture_config(&settings("client.crt", "ca.pem")));
    assert!(error.starts_with("private key in ca.pem:"), "{error}");
}

#[test]
fn a_key_that_does_not_belong_to_the_certificate_is_refused() {
    let error = error_text(fixture_config(&settings("client.crt", "other.key")));
    assert!(error.contains("KeyMismatch"), "{error}");
}

#[test]
fn skipping_certificate_verification_still_checks_handshake_signatures() {
    let verifier = NoVerify(aws_lc_rs::default_provider().signature_verification_algorithms);
    let cert = CertificateDer::from_pem_slice(CLIENT_CERT).unwrap();
    let name = ServerName::try_from("broker.example").unwrap();
    verifier
        .verify_server_cert(
            &cert,
            &[],
            &name,
            &[],
            UnixTime::since_unix_epoch(std::time::Duration::ZERO),
        )
        .unwrap();

    let key = PrivateKeyDer::from_pem_slice(CLIENT_KEY).unwrap();
    let signing_key = aws_lc_rs::sign::any_supported_type(&key).unwrap();
    let signer = signing_key.choose_scheme(&verifier.supported_verify_schemes()).unwrap();
    let message = b"test handshake transcript";
    let signature = signer.sign(message).unwrap();
    let mut encoded = Vec::new();
    signer.scheme().encode(&mut encoded);
    (u16::try_from(signature.len()).unwrap()).encode(&mut encoded);
    encoded.extend_from_slice(&signature);
    let signed = DigitallySignedStruct::read(&mut Reader::init(&encoded)).unwrap();
    assert!(verifier.verify_tls12_signature(message, &cert, &signed).is_ok());
    assert!(verifier.verify_tls13_signature(message, &cert, &signed).is_ok());
    assert!(
        verifier
            .verify_tls12_signature(b"different transcript", &cert, &signed)
            .is_err()
    );
    assert!(
        verifier
            .verify_tls13_signature(b"different transcript", &cert, &signed)
            .is_err()
    );
}

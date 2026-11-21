use super::*;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls");
const CA_PEM: &[u8] = include_bytes!("../../tests/fixtures/go_tls/ca1.pem");

fn fixture(name: &str) -> String {
    format!("{FIXTURES}/{name}")
}

fn settings(client_cert_file: String, client_key_file: String) -> TlsSettings {
    TlsSettings { skip_verify: false, root_cas_pem: Some(CA_PEM.to_vec()), client_cert_file, client_key_file }
}

fn error_text(result: Result<Arc<ClientConfig>>) -> String {
    match result {
        Ok(_) => panic!("the configuration was accepted"),
        Err(error) => error.to_string(),
    }
}

#[test]
fn the_system_roots_are_used_without_a_ca_bundle() {
    client_config(&TlsSettings::default()).unwrap();
}

#[test]
fn a_ca_bundle_replaces_the_system_roots() {
    client_config(&settings(String::new(), String::new())).unwrap();
}

#[test]
fn a_provider_without_cipher_suites_is_an_error() {
    let provider = Arc::new(CryptoProvider { cipher_suites: Vec::new(), ..aws_lc_rs::default_provider() });
    assert!(error_text(client_config_with(&TlsSettings::default(), provider)).contains("no usable cipher suites"));
}

#[test]
fn skipping_the_verification_still_takes_the_client_certificate() {
    let skipping = |client_cert_file: String, client_key_file: String| TlsSettings { skip_verify: true, ..settings(client_cert_file, client_key_file) };
    client_config(&skipping(String::new(), String::new())).unwrap();
    client_config(&skipping(fixture("valid.crt"), fixture("valid.key"))).unwrap();
    assert!(error_text(client_config(&skipping(fixture("valid.crt"), fixture("ca2leaf.key")))).starts_with("tls: "));
}

#[test]
fn a_client_certificate_needs_both_files() {
    client_config(&settings(fixture("valid.crt"), String::new())).unwrap();
    client_config(&settings(String::new(), fixture("valid.key"))).unwrap();
    client_config(&settings(fixture("valid.crt"), fixture("valid.key"))).unwrap();
}

#[test]
fn a_missing_client_file_is_a_tls_error() {
    let missing = fixture("absent.pem");
    assert!(error_text(client_config(&settings(missing.clone(), fixture("valid.key")))).starts_with("tls: "));
    assert!(error_text(client_config(&settings(fixture("valid.crt"), missing))).starts_with("tls: "));
}

#[test]
fn a_client_key_file_without_a_key_names_the_file() {
    let not_a_key = fixture("ca1.pem");
    let error = error_text(client_config(&settings(fixture("valid.crt"), not_a_key.clone())));
    assert!(error.contains(&format!("private key in {not_a_key}")), "{error}");
}

#[test]
fn a_key_that_does_not_belong_to_the_certificate_is_refused() {
    assert!(error_text(client_config(&settings(fixture("valid.crt"), fixture("ca2leaf.key")))).starts_with("tls: "));
}

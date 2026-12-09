use super::*;

#[test]
fn key_id_replication_is_on_unless_the_environment_turns_it_off() {
    assert!(replicate_key_id(), "replicating KMS key IDs is the default; only S3LITE_KMS_REPLICATE_KEYID=off turns it off");
}

#[test]
fn x509_key_pair_keeps_the_chain_and_the_first_private_key() {
    let pair = x509_key_pair(&cert_pem(&[1u8; 32]), &key_pem(&[1u8; 32])).expect("a certificate and a key");
    assert_eq!(pair.certificate.iter().map(|der| public_key_of(der)).collect::<Vec<_>>(), vec![verifying_key(&[1u8; 32])], "the single certificate of the input is kept");
    assert_eq!(pair.private_key, pkcs8(&[1u8; 32]), "the private key is the DER of the PEM block");

    let chain = format!("{}{}", String::from_utf8_lossy(&cert_pem(&[1u8; 32])), String::from_utf8_lossy(&cert_pem(&[2u8; 32])));
    let pair = x509_key_pair(chain.as_bytes(), &key_pem(&[1u8; 32])).expect("a chain of two certificates");
    assert_eq!(pair.certificate.iter().map(|der| public_key_of(der)).collect::<Vec<_>>(), vec![verifying_key(&[1u8; 32]), verifying_key(&[2u8; 32])], "every certificate of the chain is kept, in order");
}

#[test]
fn x509_key_pair_reports_what_its_pem_input_is_missing() {
    let error = err_of(x509_key_pair(b"not a certificate at all", &key_pem(&[1u8; 32])), "no PEM block in the certificate input");
    assert_eq!(error.to_string(), "tls: failed to find any PEM data in certificate input");

    let error = err_of(x509_key_pair(b"-----BEGIN CERTIFICATE-----\n!! not base64 !!\n-----END CERTIFICATE-----\n", &key_pem(&[1u8; 32])), "a certificate body that is not base64");
    assert!(error.to_string().starts_with("tls: failed to parse certificate PEM data: "), "the parse error is kept: {error}");

    let error = err_of(x509_key_pair(&cert_pem(&[1u8; 32]), b"not a key at all"), "no PEM block in the key input");
    assert_eq!(error.to_string(), "tls: failed to find any PEM data in key input");

    let error = err_of(x509_key_pair(&cert_pem(&[1u8; 32]), b"-----BEGIN PRIVATE KEY-----\n!! not base64 !!\n-----END PRIVATE KEY-----\n"), "a key body that is not base64");
    assert!(error.to_string().starts_with("tls: failed to parse private key PEM data: "), "the parse error is kept: {error}");
}

#[test]
fn load_kes_key_pair_reads_both_files_and_keeps_an_unencrypted_key() {
    let _env = KmsEnv::new();
    let cert = TempPath::file("kes-cert", &cert_pem(&[5u8; 32]));
    let key = TempPath::file("kes-key", &key_pem(&[5u8; 32]));

    let pair = load_kes_key_pair(&cert.text(), &key.text()).expect("a key pair on disk");
    assert_eq!(pair.certificate.iter().map(|der| public_key_of(der)).collect::<Vec<_>>(), vec![verifying_key(&[5u8; 32])], "the certificate of the file is the one the client gets");
    assert_eq!(pair.private_key, pkcs8(&[5u8; 32]), "an unencrypted key is passed through unchanged");

    let error = err_of(load_kes_key_pair("/s3lite-crypto-absent/cert.pem", &key.text()), "no certificate file");
    assert!(error.to_string().starts_with("Unable to load KES client certificate as specified by the shell environment: "), "the missing file is named: {error}");

    let error = err_of(load_kes_key_pair(&cert.text(), "/s3lite-crypto-absent/key.pem"), "no private key file");
    assert!(error.to_string().starts_with("Unable to load KES client private key as specified by the shell environment: "), "the missing file is named: {error}");
}

#[test]
fn load_kes_key_pair_decrypts_a_legacy_encrypted_key_with_the_password() {
    let _env = KmsEnv::new();
    let cert = TempPath::file("kes-cert", &cert_pem(&[3u8; 32]));
    let key = TempPath::file("kes-key", ENCRYPTED_KEY_PEM.as_bytes());

    _env.set(ENV_KES_CLIENT_PASSWORD, "s3lite-test-passphrase");
    let pair = load_kes_key_pair(&cert.text(), &key.text()).expect("the encrypted key of the fixture");
    assert_eq!(pair.private_key, pkcs8(&[3u8; 32]), "the decrypted block holds the PKCS#8 key of the seed 0x03");

    _env.set(ENV_KES_CLIENT_PASSWORD, "another password");
    let error = err_of(load_kes_key_pair(&cert.text(), &key.text()), "a wrong password");
    assert_eq!(error.to_string(), "Unable to decrypt KES client private key as specified by the shell environment: x509: decryption password incorrect");

    _env.set(ENV_KES_CLIENT_PASSWORD, "");
    let error = err_of(load_kes_key_pair(&cert.text(), &key.text()), "no password at all");
    assert!(error.to_string().starts_with("Unable to decrypt KES client private key as specified by the shell environment: "), "an empty password does not open the key: {error}");
}

#[test]
fn load_kes_key_pair_refuses_a_private_key_file_that_is_not_one_key() {
    let _env = KmsEnv::new();
    let cert = TempPath::file("kes-cert", &cert_pem(&[5u8; 32]));

    let two_keys = format!("{}{}", String::from_utf8_lossy(&key_pem(&[5u8; 32])), String::from_utf8_lossy(&key_pem(&[6u8; 32])));
    let key = TempPath::file("kes-two-keys", two_keys.as_bytes());
    let error = err_of(load_kes_key_pair(&cert.text(), &key.text()), "a key file with a second PEM block");
    assert_eq!(error.to_string(), "Unable to load KES client private key as specified by the shell environment: private key contains additional data");

    let key = TempPath::file("kes-no-pem", b"this is not a PEM file");
    // Only the failure of the decryption itself names the private key; a key file that x509_key_pair cannot read
    // is reported through the outer message, which names the certificate.
    let error = err_of(load_kes_key_pair(&cert.text(), &key.text()), "a key file without a PEM block");
    assert_eq!(error.to_string(), "Unable to load KES client certificate as specified by the shell environment: tls: failed to find any PEM data in key input");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_client_certificate_of_an_api_key_is_generated_once_and_never_read_from_disk() {
    let _env = KmsEnv::new();
    let token = CancellationToken::new();
    _env.set(ENV_KESAPI_KEY, &api_key_text(&[4u8; 32]));

    let source = kes_client_certificate_source(&token).expect("a certificate from the API key");
    let first = source();
    let second = source();
    assert_eq!(second.certificate, first.certificate, "the certificate is generated once for the key, not for every request");
    assert_eq!(first.private_key, pkcs8(&[4u8; 32]), "the private key is the one the API key carries");
    assert_eq!(public_key_of(&first.certificate[0]), verifying_key(&[4u8; 32]), "the client authenticates as the holder of the API key");
    token.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_client_certificate_of_mtls_is_loaded_from_its_two_files() {
    let _env = KmsEnv::new();
    let token = CancellationToken::new();
    let cert = TempPath::file("mtls-cert", &cert_pem(&[8u8; 32]));
    let key = TempPath::file("mtls-key", &key_pem(&[8u8; 32]));
    _env.set(ENV_KES_CLIENT_CERT, &cert.text());
    _env.set(ENV_KES_CLIENT_KEY, &key.text());

    let source = kes_client_certificate_source(&token).expect("an mTLS key pair");
    let pair = source();
    assert_eq!(pair.certificate.iter().map(|der| public_key_of(der)).collect::<Vec<_>>(), vec![verifying_key(&[8u8; 32])], "the client authenticates with the certificate of the file");
    assert_eq!(pair.private_key, pkcs8(&[8u8; 32]), "and with the private key of the file");

    _env.set(ENV_KES_CLIENT_CERT, "/s3lite-crypto-absent/cert.pem");
    let error = err_of(kes_client_certificate_source(&token), "the certificate file is not there");
    assert!(error.to_string().starts_with("Unable to load KES client certificate as specified by the shell environment: "), "the unreadable file is named: {error}");
    token.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kes_endpoint_and_an_api_key_open_a_kes_connection() {
    let _env = KmsEnv::new();
    let server = fake_kes(vec![("GET /version", json_answer(200, json!({ "version": "mock-1" })))]).await;
    _env.kes_with_api_key(&server.endpoint);

    let kms = open_connection(CancellationToken::new(), None).await.expect("the KES of the environment");
    assert_eq!(kms.type_, MIN_KES, "the KES of the environment is a KES connection");
    assert_eq!(kms.default_key, "mykey", "the default key is the one the environment names");
    assert_eq!(kms.version().await.expect("the answer of the fake KES"), "mock-1");
    assert_eq!(server.requests(), vec![crate::kes_client::kes::kes_tests::Seen { method: "GET".into(), target: "/version".into(), body: String::new() }], "the client talked to the endpoint of the environment");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_doubled_kms_configuration_is_refused_before_anything_is_opened() {
    let _env = KmsEnv::new();
    _env.kes_with_api_key("http://kes.example:9603");
    _env.static_key(&static_key_text("mykey", &[7u8; 32]));

    let error = err_of(open_connection(CancellationToken::new(), None).await, "KES and a static key at the same time");
    assert_eq!(error.to_string(), "kms: both KES and static-key configuration are present");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_api_key_that_is_not_one_refuses_the_kes_connection() {
    let _env = KmsEnv::new();
    _env.set(ENV_KES_ENDPOINT, "http://kes.example:9603");
    _env.set(ENV_KES_DEFAULT_KEY, "mykey");
    _env.set(ENV_KESAPI_KEY, "kes:v1:not-a-key");

    let error = err_of(open_connection(CancellationToken::new(), None).await, "an API key that does not decode");
    assert_eq!(error.to_string(), "kes: invalid API key", "no KES client is built for a key that cannot be read");
}

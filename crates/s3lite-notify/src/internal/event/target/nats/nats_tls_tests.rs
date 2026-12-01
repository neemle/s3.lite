use super::NATSArgs;
use crate::internal::event::target::test_queue_directory::QueueDirectory;
use std::cell::Cell;

#[test]
fn nats_uses_the_custom_tls_configuration_only_when_server_verification_is_disabled() {
    for (tls, handshake_first, skip_verification, expected) in [
        (true, false, true, true),
        (true, false, false, false),
        (false, false, false, false),
        (false, false, true, false),
        (false, true, true, true),
    ] {
        let settings = NATSArgs { tls, tls_handshake_first: handshake_first, tls_skip_verify: skip_verification, ..Default::default() };
        let used_custom_tls = Cell::new(false);

        settings.connect_options_with_tls(|settings, options| {
            assert!(settings.tls_skip_verify);
            used_custom_tls.set(true);
            Ok(options)
        }).unwrap();

        assert_eq!(used_custom_tls.get(), expected);
    }
}

#[test]
fn a_nats_custom_tls_client_keeps_optional_client_certificate_authentication() {
    let mut settings = NATSArgs { tls: true, tls_skip_verify: true, ..Default::default() };
    settings.connect_options().unwrap();

    settings.client_cert = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.crt").into();
    settings.client_key = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/go_tls/valid.key").into();
    settings.connect_options().unwrap();

    let directory = QueueDirectory::new();
    settings.client_cert = directory.path().join("missing.crt").to_string_lossy().into_owned();
    let error = settings.connect_options().unwrap_err();
    assert!(error.to_string().contains("Unable to read the public key"));
}

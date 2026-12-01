use super::*;
use std::io::{Cursor, ErrorKind};

const MAX_PACKAGE_SIZE: usize = MAX_PAYLOAD_SIZE + HEADER_SIZE + TAG_SIZE;
const MAX_DECRYPTED_SIZE: u64 = 1 << 48;
const MAX_ENCRYPTED_SIZE: u64 = MAX_DECRYPTED_SIZE + (1 << 37);

#[test]
fn size_conversion_counts_overhead_for_each_nonempty_package() {
    for (plain, sealed) in [(0, 0), (1, 33), (65536, 65568), (65537, 65601)] {
        assert_eq!(encrypted_size(plain).unwrap(), sealed);
        assert_eq!(decrypted_size(sealed).unwrap(), plain);
    }
    assert_eq!(encrypted_size(MAX_DECRYPTED_SIZE).unwrap(), MAX_ENCRYPTED_SIZE);
    assert_eq!(decrypted_size(MAX_ENCRYPTED_SIZE).unwrap(), MAX_DECRYPTED_SIZE);
}

#[test]
fn size_conversion_refuses_counts_beyond_the_format_and_incomplete_packages() {
    let error = encrypted_size(MAX_DECRYPTED_SIZE + 1).unwrap_err();
    assert_eq!(error.downcast_ref::<SioError>(), Some(&ERR_PLAINTEXT_TOO_LARGE));
    let error = decrypted_size(MAX_ENCRYPTED_SIZE + 1).unwrap_err();
    assert_eq!(error.downcast_ref::<SioError>(), Some(&ERR_CIPHERTEXT_TOO_LARGE));
    for tail in [1, 16, 32] {
        let error = decrypted_size(MAX_PACKAGE_SIZE as u64 + tail).unwrap_err();
        assert_eq!(error.downcast_ref::<SioError>(), Some(&ERR_PAYLOAD_TOO_SHORT));
    }
    assert_eq!(ERR_PAYLOAD_TOO_SHORT.to_string(), "sio: payload too short");
}

#[test]
fn empty_dare_input_produces_no_package_or_plaintext() {
    let ciphertext = seal_dare(b"", dare_config());
    assert!(ciphertext.is_empty());
    assert!(
        decrypt_buffer(Vec::new(), ciphertext.as_slice(), dare_config())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn invalid_version_bounds_and_unknown_cipher_ids_are_refused_as_configuration_errors() {
    for (min_version, max_version) in [(0x11, VERSION20), (VERSION10, 0x21), (VERSION20, VERSION10)] {
        let config = Config {
            min_version,
            max_version,
            ..dare_config()
        };
        assert_eq!(config.settings().err(), Some(ERR_UNSUPPORTED_VERSION));
    }
    let config = Config {
        cipher_suites: vec![AES_GCM, 0xff],
        ..dare_config()
    };
    assert_eq!(config.settings().err(), Some(ERR_UNSUPPORTED_CIPHER));
}

#[test]
fn dare_v1_honors_the_initial_sequence_number_and_accepts_a_generated_nonce() {
    let config = Config {
        min_version: VERSION10,
        max_version: VERSION10,
        sequence_number: 19,
        nonce: None,
        ..dare_config()
    };
    let ciphertext = seal_dare(b"legacy fragment", config.clone());
    assert_eq!(ciphertext[0], VERSION10);
    let mut output = Vec::new();
    decrypt(&mut output, &mut Cursor::new(ciphertext.as_slice()), config.clone()).unwrap();
    assert_eq!(output, b"legacy fragment");

    let wrong_sequence = Config {
        sequence_number: 20,
        ..config
    };
    assert_eq!(package_error(&ciphertext, wrong_sequence), ERR_PACKAGE_OUT_OF_ORDER);
}

#[test]
fn the_decoder_refuses_versions_outside_the_supported_range() {
    let mut legacy = seal_dare(
        b"legacy data",
        Config {
            max_version: VERSION10,
            ..dare_config()
        },
    );
    let current = seal_dare(b"current data", dare_config());
    let current_only = Config {
        min_version: VERSION20,
        ..dare_config()
    };
    let legacy_only = Config {
        max_version: VERSION10,
        ..dare_config()
    };
    assert_eq!(package_error(&legacy, current_only), ERR_UNSUPPORTED_VERSION);
    assert_eq!(package_error(&current, legacy_only), ERR_UNSUPPORTED_VERSION);
    legacy[0] = 0x01;
    assert_eq!(package_error(&legacy, dare_config()), ERR_UNSUPPORTED_VERSION);
}

#[test]
fn a_configured_cipher_allowlist_is_applied_to_the_package() {
    let ciphertext = seal_dare(b"stored package", dare_config());
    let config = Config {
        cipher_suites: vec![CHACHA20_POLY1305],
        ..dare_config()
    };
    assert_eq!(package_error(&ciphertext, config), ERR_UNSUPPORTED_CIPHER);
}

#[test]
fn a_dare_v2_stream_must_end_with_an_authenticated_final_package() {
    let contents = vec![5; MAX_PAYLOAD_SIZE + 1];
    let mut ciphertext = seal_dare(&contents, dare_config());
    ciphertext.truncate(MAX_PACKAGE_SIZE);
    assert_eq!(package_error(&ciphertext, dare_config()), ERR_UNEXPECTED_EOF);

    let mut ending = seal_dare(b"finished", dare_config());
    ending.push(0);
    assert_eq!(package_error(&ending, dare_config()), ERR_UNEXPECTED_DATA);
}

#[test]
fn dare_v2_rejects_a_short_nonfinal_package_and_nonce_disagreement() {
    let mut short = seal_dare(b"short package", dare_config());
    short[4] &= !FINAL_FLAG;
    assert_eq!(package_error(&short, dare_config()), ERR_PAYLOAD_TOO_SHORT);

    let contents = vec![8; MAX_PAYLOAD_SIZE + 1];
    let mut ciphertext = seal_dare(&contents, dare_config());
    let another_stream = seal_dare(
        &contents,
        Config {
            nonce: Some([44; 12]),
            ..dare_config()
        },
    );
    ciphertext.truncate(MAX_PACKAGE_SIZE);
    ciphertext.extend_from_slice(&another_stream[MAX_PACKAGE_SIZE..]);
    assert_eq!(package_error(&ciphertext, dare_config()), ERR_PACKAGE_OUT_OF_ORDER);
}

#[test]
fn failed_authentication_releases_no_plaintext_from_the_package() {
    let ciphertext = seal_dare(b"private payload", dare_config());
    let mut output = Vec::new();
    let wrong_key = Config {
        key: vec![26; 32],
        ..dare_config()
    };
    let error = decrypt(&mut output, &mut Cursor::new(ciphertext), wrong_key).unwrap_err();

    let io = error.downcast_ref::<std::io::Error>().unwrap();
    assert_eq!(io.kind(), ErrorKind::InvalidData);
    assert_eq!(io.get_ref().unwrap().downcast_ref::<SioError>(), Some(&NOT_AUTHENTIC));
    assert!(output.is_empty());
}

fn package_error(input: &[u8], config: Config) -> SioError {
    let error = decrypt_buffer(Vec::new(), input, config).unwrap_err();
    let io = error.downcast_ref::<std::io::Error>().unwrap();
    *io.get_ref().unwrap().downcast_ref::<SioError>().unwrap()
}

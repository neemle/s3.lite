use super::*;
use std::io::{Cursor, Read};

#[test]
fn algorithm_names_decode_supported_aliases_and_serialize_canonically() {
    for (algorithm, name, aliases) in [
        (AES_256_GCM, "AES-256-GCM", &["AES-256-GCM", "AES_256_GCM"][..]),
        (
            CHA_CHA20_POLY1305,
            "ChaCha20Poly1305",
            &["ChaCha20Poly1305", "CHACHA20_POLY1305", "ChaCha20-Poly1305"][..],
        ),
    ] {
        assert_eq!(serde_json::to_string(&algorithm).unwrap(), format!("{name:?}"));
        for alias in aliases {
            assert_eq!(
                serde_json::from_str::<Algorithm>(&format!("{alias:?}")).unwrap(),
                algorithm
            );
        }
    }
    let error = serde_json::from_str::<Algorithm>(r#""AES-128-GCM""#).unwrap_err();
    assert!(error.to_string().contains("unknown algorithm 'AES-128-GCM'"));
    let error = serde_json::from_str::<Algorithm>("null").unwrap_err();
    assert!(error.to_string().contains("expected a string"));
}

#[test]
fn chacha_stream_checks_key_length_and_round_trips_associated_data() {
    let error = CHA_CHA20_POLY1305.stream(&[3; 16]).err().unwrap();
    assert_eq!(error.downcast_ref::<SioError>(), Some(&ERR_INVALID_KEY_SIZE));

    let stream = CHA_CHA20_POLY1305.stream(&[3; 32]).unwrap();
    assert_eq!(stream.nonce_size(), 8);
    let nonce = [4; 8];
    let ad = Some(b"bucket configuration".as_slice());
    let mut ciphertext = Vec::new();
    stream
        .encrypt_reader(Cursor::new(b"encoded value"), &nonce, ad)
        .read_to_end(&mut ciphertext)
        .unwrap();
    let mut plaintext = Vec::new();
    stream
        .decrypt_reader(Cursor::new(ciphertext), &nonce, ad)
        .read_to_end(&mut plaintext)
        .unwrap();
    assert_eq!(plaintext, b"encoded value");
}

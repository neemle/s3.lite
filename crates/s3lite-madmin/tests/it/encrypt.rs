//! EncryptData / DecryptData: the password protected admin payload format (salt | algorithm id | nonce | DARE stream).
use s3lite_madmin::*;

const PASSWORD: &str = "correct horse battery staple";

fn algorithms() -> [(EncryptAlgorithm, u8); 3] {
    [(AlgorithmAES256GCM, 0x00), (AlgorithmChaCha20Poly1305, 0x01), (AlgorithmPBKDF2AESGCM, 0x02)]
}

#[test]
fn every_algorithm_round_trips_and_labels_the_stream() {
    let data: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    for (alg, id) in algorithms() {
        let sealed = EncryptDataWith(alg, PASSWORD, &data).unwrap();
        assert_eq!(sealed[32], id);
        assert!(IsEncrypted(&sealed));
        assert!(sealed.len() > data.len() + 41);
        assert_eq!(DecryptData(PASSWORD, &sealed[..]).unwrap(), data, "{:?}", alg);
    }
}

#[test]
fn empty_and_small_payloads_round_trip() {
    for data in [&b""[..], &b"x"[..], &[7u8; 65_536][..]] {
        let sealed = EncryptData(PASSWORD, data).unwrap();
        assert!(IsEncrypted(&sealed) || data.is_empty() && sealed.len() > 32);
        assert_eq!(DecryptData(PASSWORD, &sealed[..]).unwrap(), data);
    }
}

#[test]
fn the_default_algorithm_follows_the_cpu() {
    let sealed = EncryptData(PASSWORD, b"payload").unwrap();
    let native_aes = s3lite_sio::sioutil::NativeAES();
    assert_eq!(sealed[32], if native_aes { 0x00 } else { 0x01 });
}

#[test]
fn salts_and_nonces_are_fresh() {
    let a = EncryptDataWith(AlgorithmPBKDF2AESGCM, PASSWORD, b"same").unwrap();
    let b = EncryptDataWith(AlgorithmPBKDF2AESGCM, PASSWORD, b"same").unwrap();
    assert_ne!(a, b);
    assert_ne!(a[..32], b[..32]);
}

#[test]
fn a_wrong_password_or_tampered_data_is_malicious() {
    let sealed = EncryptDataWith(AlgorithmPBKDF2AESGCM, PASSWORD, b"secret payload").unwrap();
    let wrong = DecryptData("other password", &sealed[..]).unwrap_err();
    assert_eq!(wrong.to_string(), ErrMaliciousData().to_string());
    let mut flipped = sealed.clone();
    let last = flipped.len() - 1;
    flipped[last] ^= 1;
    assert_eq!(DecryptData(PASSWORD, &flipped[..]).unwrap_err().to_string(), ErrMaliciousData().to_string());
}

#[test]
fn headers_are_validated() {
    let sealed = EncryptDataWith(AlgorithmChaCha20Poly1305, PASSWORD, b"p").unwrap();
    for cut in [0, 10, 32, 33, 40] {
        let err = DecryptData(PASSWORD, &sealed[..cut]).unwrap_err();
        assert_eq!(err.to_string(), ErrUnexpectedHeader().to_string(), "cut at {}", cut);
    }
    let mut bad_id = sealed.clone();
    bad_id[32] = 0x7f;
    assert!(DecryptData(PASSWORD, &bad_id[..]).unwrap_err().to_string().contains("invalid encryption algorithm ID"));
    assert!(!IsEncrypted(&bad_id));
    assert!(!IsEncrypted(&sealed[..32]));
    assert!(!IsEncrypted(&[]));
}

#[test]
fn a_truncated_or_failing_source_is_an_error() {
    struct Broken;
    impl std::io::Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "pipe closed"))
        }
    }
    let sealed = EncryptDataWith(AlgorithmPBKDF2AESGCM, PASSWORD, &vec![1u8; 100_000]).unwrap();
    // header (32 salt + 1 id + 8 nonce), then the source fails
    assert!(DecryptData(PASSWORD, std::io::Read::chain(&sealed[..41], Broken)).is_err());
    // a stream cut inside a package is not authentic
    let cut = DecryptData(PASSWORD, &sealed[..sealed.len() / 2]).unwrap_err();
    assert_eq!(cut.to_string(), ErrMaliciousData().to_string());
}

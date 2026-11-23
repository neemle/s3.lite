//! Format constants, configuration validation, sizes, round trips and golden structure.
use crate::common::{
    Mode, PKG, Pos, SlowSink, Src, TestWriter, V10, V20, Writer, cfg, data, key, open, open_cfg,
    reference, root, seal,
};
use s3lite_sio::{
    AES_GCM, CHACHA20_POLY1305, Config, DEFAULT_BUF_SIZE, DareReader, ERR_CIPHERTEXT_TOO_LARGE,
    ERR_INVALID_KEY_SIZE, ERR_NOT_AUTHENTIC, ERR_PACKAGE_OUT_OF_ORDER, ERR_PAYLOAD_TOO_SHORT,
    ERR_PLAINTEXT_TOO_LARGE, ERR_UNEXPECTED_DATA, ERR_UNEXPECTED_EOF, ERR_UNSUPPORTED_CIPHER,
    ERR_UNSUPPORTED_VERSION, NOT_AUTHENTIC, SioError, VERSION10, VERSION20, decrypt,
    decrypt_buffer, decrypt_reader, decrypt_writer, decrypted_size, encrypt, encrypt_reader,
    encrypted_size, sioutil,
};

const SIZES: [usize; 9] = [0, 1, 100, 65535, 65536, 65537, 131072, 131073, 200000];

#[test]
fn constants_match_the_go_package() {
    assert_eq!((VERSION10, VERSION20), (0x10, 0x20));
    assert_eq!((AES_GCM, CHACHA20_POLY1305), (0, 1));
    assert_eq!(DEFAULT_BUF_SIZE, 16384);
}

#[test]
fn round_trip_matrix_covers_versions_ciphers_and_package_boundaries() {
    for version in [V10, V20] {
        for cipher in [AES_GCM, CHACHA20_POLY1305] {
            for n in SIZES {
                let plain = data(n);
                let ct = seal(cfg(version, cipher), &plain);
                assert_eq!(ct.len() as u64, encrypted_size(n as u64).unwrap(), "v{version:#x} c{cipher} n={n}");
                assert_eq!(decrypted_size(ct.len() as u64).unwrap(), n as u64);
                assert_eq!(open(&ct).unwrap(), plain, "v{version:#x} c{cipher} n={n}");
            }
        }
    }
}

#[test]
fn empty_plaintext_is_an_empty_ciphertext_and_back() {
    for version in [V10, V20] {
        assert!(seal(cfg(version, AES_GCM), b"").is_empty());
    }
    assert_eq!(open(b"").unwrap(), b"");
}

#[test]
fn packages_follow_the_documented_layout() {
    for version in [V10, V20] {
        for cipher in [AES_GCM, CHACHA20_POLY1305] {
            let plain = data(150000);
            let ct = seal(cfg(version, cipher), &plain);
            let rand = [7u8; 12];
            let mut expect = Vec::new();
            for (i, chunk) in plain.chunks(65536).enumerate() {
                let last = (i + 1) * 65536 >= plain.len();
                expect.extend(reference(Pos { version, cipher, seq: i as u32, last }, rand, chunk));
            }
            assert_eq!(hex::encode(&ct), hex::encode(&expect), "v{version:#x} cipher {cipher}");
        }
    }
}

#[test]
fn the_first_sequence_number_is_honoured_and_wraps() {
    for version in [V10, V20] {
        let mut config = cfg(version, AES_GCM);
        config.sequence_number = u32::MAX;
        let plain = data(70000);
        let ct = seal(config, &plain);
        let mut expect = reference(Pos { version, cipher: AES_GCM, seq: u32::MAX, last: false }, [7; 12], &plain[..65536]);
        expect.extend(reference(Pos { version, cipher: AES_GCM, seq: 0, last: true }, [7; 12], &plain[65536..]));
        assert_eq!(ct, expect);
        let mut wrong = open_cfg();
        wrong.sequence_number = 1;
        assert!(decrypt_buffer(Vec::new(), &ct, wrong).is_err());
        let mut right = open_cfg();
        right.sequence_number = u32::MAX;
        assert_eq!(decrypt_buffer(Vec::new(), &ct, right).unwrap(), plain);
    }
}

#[test]
fn a_random_nonce_is_generated_when_none_is_given() {
    let config = Config { key: key(), ..Default::default() };
    let test_seal = seal(config.clone(), b"same input");
    let other_seal = seal(config, b"same input");
    assert_ne!(test_seal, other_seal);
    assert_eq!(open(&test_seal).unwrap(), b"same input");
    assert_eq!(test_seal[0], VERSION20, "the newest version is the default");
}

#[test]
fn the_default_cipher_follows_the_hardware() {
    let ct = seal(Config { key: key(), ..Default::default() }, b"x");
    let want = if sioutil::native_aes() { AES_GCM } else { CHACHA20_POLY1305 };
    assert_eq!(ct[1], want);
}

#[test]
fn encryption_uses_the_first_configured_cipher_and_decryption_accepts_the_list() {
    let mut config = cfg(V20, CHACHA20_POLY1305);
    config.cipher_suites = vec![CHACHA20_POLY1305, AES_GCM];
    let ct = seal(config, b"abc");
    assert_eq!(ct[1], CHACHA20_POLY1305);
    let only_aes = Config { key: key(), cipher_suites: vec![AES_GCM], ..Default::default() };
    let error = decrypt_buffer(Vec::new(), &ct, only_aes).unwrap_err();
    assert_eq!(root(&error), ERR_UNSUPPORTED_CIPHER);
}

fn bad_configs() -> Vec<(Config, SioError)> {
    let bad = |f: fn(&mut Config)| {
        let mut value = open_cfg();
        f(&mut value);
        value
    };
    vec![
        (bad(|value| value.key = vec![0; 31]), ERR_INVALID_KEY_SIZE),
        (bad(|value| value.key = Vec::new()), ERR_INVALID_KEY_SIZE),
        (bad(|value| value.min_version = 0x30), ERR_UNSUPPORTED_VERSION),
        (bad(|value| value.max_version = 0x11), ERR_UNSUPPORTED_VERSION),
        (bad(|value| (value.min_version, value.max_version) = (V20, V10)), ERR_UNSUPPORTED_VERSION),
        (bad(|value| value.cipher_suites = vec![AES_GCM, 9]), ERR_UNSUPPORTED_CIPHER),
    ]
}

#[test]
fn invalid_configs_are_rejected_by_the_one_shot_and_buffer_functions() {
    for (value, want) in bad_configs() {
        let mut sink = TestWriter::default();
        let r1 = encrypt(&mut sink, &mut Src::new(b"x"), value.clone());
        let r2 = decrypt(&mut sink, &mut Src::new(b"x"), value.clone());
        let r3 = decrypt_buffer(Vec::new(), &b"x"[..], value).map(|_| 0);
        for item in [r1, r2, r3] {
            assert_eq!(root(&item.unwrap_err()), want);
        }
    }
}

#[test]
fn invalid_configs_are_rejected_by_the_reader_and_decrypt_writer_constructors() {
    for (value, want) in bad_configs() {
        let r1 = encrypt_reader::<_, DareReader<Src>>(Src::new(b"x"), value.clone()).map(|_| ());
        let r2 = decrypt_reader::<_, DareReader<Src>>(Src::new(b"x"), value.clone()).map(|_| ());
        let r3 = decrypt_writer::<_, Writer>(SlowSink::new(Mode::Slow, 1).0, value).map(|_| ());
        for item in [r1, r2, r3] {
            assert_eq!(root(&item.unwrap_err()), want);
        }
    }
}

#[test]
fn error_messages_are_the_sio_go_messages() {
    assert_eq!(NOT_AUTHENTIC.to_string(), "sio: data is not authentic");
    assert_eq!(ERR_NOT_AUTHENTIC, NOT_AUTHENTIC);
    let all = [
        (ERR_UNEXPECTED_EOF, "sio: unexpected EOF"),
        (ERR_UNEXPECTED_DATA, "sio: unexpected data after final package"),
        (ERR_INVALID_KEY_SIZE, "sio: invalid key size"),
        (ERR_UNSUPPORTED_VERSION, "sio: unsupported version"),
        (ERR_UNSUPPORTED_CIPHER, "sio: unsupported cipher suite"),
        (ERR_PACKAGE_OUT_OF_ORDER, "sio: sequence number mismatch"),
        (ERR_PAYLOAD_TOO_SHORT, "sio: payload too short"),
        (ERR_PLAINTEXT_TOO_LARGE, "sio: plaintext is too large"),
        (ERR_CIPHERTEXT_TOO_LARGE, "sio: ciphertext is too large"),
    ];
    for (entry, message) in all {
        assert_eq!(entry.to_string(), message);
        assert_eq!(format!("{entry:?}"), format!("SioError({message:?})"));
        let boxed: Box<dyn std::error::Error> = Box::new(entry);
        assert_eq!(boxed.to_string(), message);
    }
}

#[test]
fn encrypted_size_computes_the_exact_ciphertext_length() {
    assert_eq!(encrypted_size(0).unwrap(), 0);
    assert_eq!(encrypted_size(1).unwrap(), 33);
    assert_eq!(encrypted_size(65535).unwrap(), 65535 + 32);
    assert_eq!(encrypted_size(65536).unwrap(), PKG as u64);
    assert_eq!(encrypted_size(65537).unwrap(), PKG as u64 + 33);
    assert!(encrypted_size(1 << 48).is_ok());
    let error = encrypted_size((1 << 48) + 1).unwrap_err();
    assert_eq!(root(&error), ERR_PLAINTEXT_TOO_LARGE);
}

#[test]
fn decrypted_size_computes_the_exact_plaintext_length_and_rejects_impossible_sizes() {
    assert_eq!(decrypted_size(0).unwrap(), 0);
    assert_eq!(decrypted_size(33).unwrap(), 1);
    assert_eq!(decrypted_size(PKG as u64).unwrap(), 65536);
    assert_eq!(decrypted_size(PKG as u64 + 33).unwrap(), 65537);
    for short in [1u64, 31, 32, PKG as u64 + 32] {
        assert_eq!(root(&decrypted_size(short).unwrap_err()), ERR_PAYLOAD_TOO_SHORT, "size {short}");
    }
    assert_eq!(decrypted_size(0).unwrap(), 0);
}

#[test]
fn decrypted_size_has_an_upper_bound_and_inverts_encrypted_size() {
    let max = (1u64 << 48) + 32 * (1u64 << 32);
    assert_eq!(decrypted_size(max).unwrap(), 1 << 48);
    assert_eq!(root(&decrypted_size(max + 1).unwrap_err()), ERR_CIPHERTEXT_TOO_LARGE);
    for n in [1u64, 65535, 65536, 65537, 1 << 20, (1 << 48) - 1] {
        assert_eq!(decrypted_size(encrypted_size(n).unwrap()).unwrap(), n);
    }
}

#[test]
fn decrypt_buffer_appends_to_the_destination() {
    let ct = seal(cfg(V20, AES_GCM), b"payload");
    let plain = decrypt_buffer(b"pre-".to_vec(), &ct, open_cfg()).unwrap();
    assert_eq!(plain, b"pre-payload");
    let from_none = decrypt_buffer(None::<Vec<u8>>, &ct, open_cfg()).unwrap();
    assert_eq!(from_none, b"payload");
    let from_vec_source = decrypt_buffer(Vec::new(), &ct, open_cfg()).unwrap();
    assert_eq!(from_vec_source, b"payload");
}

#[test]
fn one_shot_functions_report_the_byte_count() {
    let plain = data(100000);
    let mut ct = TestWriter::default();
    let n = encrypt(&mut ct, &mut Src::new(&plain), cfg(V20, AES_GCM)).unwrap();
    assert_eq!(n, ct.out.len() as u64);
    let mut back = TestWriter::default();
    let test_decrypt = decrypt(&mut back, &mut Src::new(&ct.out), open_cfg()).unwrap();
    assert_eq!((test_decrypt, back.out), (100000, plain));
}

#[test]
fn one_shot_functions_surface_reader_and_writer_failures() {
    let mut sink = TestWriter::default();
    let error = encrypt(&mut sink, &mut Src::failing(&data(10)), cfg(V20, AES_GCM)).unwrap_err();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().to_string(), "boom");
    let mut w = TestWriter { fail_write: true, ..Default::default() };
    let error = encrypt(&mut w, &mut Src::new(&data(10)), cfg(V20, AES_GCM)).unwrap_err();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().to_string(), "disk full");
    let ct = seal(cfg(V20, AES_GCM), &data(10));
    let error = decrypt(&mut w, &mut Src::new(&ct), open_cfg()).unwrap_err();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().to_string(), "disk full");
}

//! Format constants, configuration validation, sizes, round trips and golden structure.
use crate::common::*;
use s3lite_sio::*;

const SIZES: [usize; 9] = [0, 1, 100, 65535, 65536, 65537, 131072, 131073, 200000];

#[test]
fn constants_match_the_go_package() {
    assert_eq!((Version10, Version20), (0x10, 0x20));
    assert_eq!((AES_GCM, CHACHA20_POLY1305), (0, 1));
    assert_eq!(DefaultBufSize, 16384);
}

#[test]
fn round_trip_matrix_covers_versions_ciphers_and_package_boundaries() {
    for version in [V10, V20] {
        for cipher in [AES_GCM, CHACHA20_POLY1305] {
            for n in SIZES {
                let plain = data(n);
                let ct = seal(cfg(version, cipher), &plain);
                assert_eq!(ct.len() as u64, EncryptedSize(n as u64).unwrap(), "v{version:#x} c{cipher} n={n}");
                assert_eq!(DecryptedSize(ct.len() as u64).unwrap(), n as u64);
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
        let mut c = cfg(version, AES_GCM);
        c.SequenceNumber = u32::MAX;
        let plain = data(70000);
        let ct = seal(c.clone(), &plain);
        let mut expect = reference(Pos { version, cipher: AES_GCM, seq: u32::MAX, last: false }, [7; 12], &plain[..65536]);
        expect.extend(reference(Pos { version, cipher: AES_GCM, seq: 0, last: true }, [7; 12], &plain[65536..]));
        assert_eq!(ct, expect);
        let mut wrong = open_cfg();
        wrong.SequenceNumber = 1;
        assert!(DecryptBuffer(Vec::new(), &ct, wrong).is_err());
        let mut right = open_cfg();
        right.SequenceNumber = u32::MAX;
        assert_eq!(DecryptBuffer(Vec::new(), &ct, right).unwrap(), plain);
    }
}

#[test]
fn a_random_nonce_is_generated_when_none_is_given() {
    let c = Config { Key: key(), ..Default::default() };
    let a = seal(c.clone(), b"same input");
    let b = seal(c, b"same input");
    assert_ne!(a, b);
    assert_eq!(open(&a).unwrap(), b"same input");
    assert_eq!(a[0], Version20, "the newest version is the default");
}

#[test]
fn the_default_cipher_follows_the_hardware() {
    let ct = seal(Config { Key: key(), ..Default::default() }, b"x");
    let want = if sioutil::NativeAES() { AES_GCM } else { CHACHA20_POLY1305 };
    assert_eq!(ct[1], want);
}

#[test]
fn encryption_uses_the_first_configured_cipher_and_decryption_accepts_the_list() {
    let mut c = cfg(V20, CHACHA20_POLY1305);
    c.CipherSuites = vec![CHACHA20_POLY1305, AES_GCM];
    let ct = seal(c, b"abc");
    assert_eq!(ct[1], CHACHA20_POLY1305);
    let only_aes = Config { Key: key(), CipherSuites: vec![AES_GCM], ..Default::default() };
    let err = DecryptBuffer(Vec::new(), &ct, only_aes).unwrap_err();
    assert_eq!(root(&err), ErrUnsupportedCipher);
}

fn bad_configs() -> Vec<(Config, SioError)> {
    let bad = |f: fn(&mut Config)| {
        let mut c = open_cfg();
        f(&mut c);
        c
    };
    vec![
        (bad(|c| c.Key = vec![0; 31]), ErrInvalidKeySize),
        (bad(|c| c.Key = Vec::new()), ErrInvalidKeySize),
        (bad(|c| c.MinVersion = 0x30), ErrUnsupportedVersion),
        (bad(|c| c.MaxVersion = 0x11), ErrUnsupportedVersion),
        (bad(|c| (c.MinVersion, c.MaxVersion) = (V20, V10)), ErrUnsupportedVersion),
        (bad(|c| c.CipherSuites = vec![AES_GCM, 9]), ErrUnsupportedCipher),
    ]
}

#[test]
fn invalid_configs_are_rejected_by_the_one_shot_and_buffer_functions() {
    for (c, want) in bad_configs() {
        let mut sink = TestWriter::default();
        let r1 = Encrypt(&mut sink, &mut Src::new(b"x"), c.clone());
        let r2 = Decrypt(&mut sink, &mut Src::new(b"x"), c.clone());
        let r3 = EncryptBuffer(Vec::new(), &b"x"[..], c.clone()).map(|_| 0);
        let r4 = DecryptBuffer(Vec::new(), &b"x"[..], c).map(|_| 0);
        for r in [r1, r2, r3, r4] {
            assert_eq!(root(&r.unwrap_err()), want);
        }
    }
}

#[test]
fn invalid_configs_are_rejected_by_the_reader_and_writer_constructors() {
    for (c, want) in bad_configs() {
        let r1 = EncryptReader::<_, DareReader<Src>>(Src::new(b"x"), c.clone()).map(|_| ());
        let r2 = DecryptReader::<_, DareReader<Src>>(Src::new(b"x"), c.clone()).map(|_| ());
        let r3 = EncryptWriter::<_, DareWriter<TestWriter>>(TestWriter::default(), c.clone()).map(|_| ());
        let r4 = DecryptWriter::<_, DareWriter<TestWriter>>(TestWriter::default(), c).map(|_| ());
        for r in [r1, r2, r3, r4] {
            assert_eq!(root(&r.unwrap_err()), want);
        }
    }
}

#[test]
fn error_messages_are_the_sio_go_messages() {
    assert_eq!(NotAuthentic.to_string(), "sio: data is not authentic");
    assert_eq!(ErrNotAuthentic, NotAuthentic);
    let all = [
        (ErrUnexpectedEOF, "sio: unexpected EOF"),
        (ErrUnexpectedData, "sio: unexpected data after final package"),
        (ErrInvalidKeySize, "sio: invalid key size"),
        (ErrUnsupportedVersion, "sio: unsupported version"),
        (ErrUnsupportedCipher, "sio: unsupported cipher suite"),
        (ErrPackageOutOfOrder, "sio: sequence number mismatch"),
        (ErrPayloadTooShort, "sio: payload too short"),
        (ErrPlaintextTooLarge, "sio: plaintext is too large"),
        (ErrCiphertextTooLarge, "sio: ciphertext is too large"),
    ];
    for (e, msg) in all {
        assert_eq!(e.to_string(), msg);
        assert_eq!(format!("{e:?}"), format!("SioError({msg:?})"));
        let boxed: Box<dyn std::error::Error> = Box::new(e);
        assert_eq!(boxed.to_string(), msg);
    }
}

#[test]
fn encrypted_size_computes_the_exact_ciphertext_length() {
    assert_eq!(EncryptedSize(0).unwrap(), 0);
    assert_eq!(EncryptedSize(1).unwrap(), 33);
    assert_eq!(EncryptedSize(65535).unwrap(), 65535 + 32);
    assert_eq!(EncryptedSize(65536).unwrap(), PKG as u64);
    assert_eq!(EncryptedSize(65537).unwrap(), PKG as u64 + 33);
    assert!(EncryptedSize(1 << 48).is_ok());
    let err = EncryptedSize((1 << 48) + 1).unwrap_err();
    assert_eq!(root(&err), ErrPlaintextTooLarge);
}

#[test]
fn decrypted_size_computes_the_exact_plaintext_length_and_rejects_impossible_sizes() {
    assert_eq!(DecryptedSize(0).unwrap(), 0);
    assert_eq!(DecryptedSize(33).unwrap(), 1);
    assert_eq!(DecryptedSize(PKG as u64).unwrap(), 65536);
    assert_eq!(DecryptedSize(PKG as u64 + 33).unwrap(), 65537);
    for short in [1u64, 31, 32, PKG as u64 + 32] {
        assert_eq!(root(&DecryptedSize(short).unwrap_err()), ErrPayloadTooShort, "size {short}");
    }
    assert_eq!(DecryptedSize(0).unwrap(), 0);
}

#[test]
fn decrypted_size_has_an_upper_bound_and_inverts_encrypted_size() {
    let max = (1u64 << 48) + 32 * (1u64 << 32);
    assert_eq!(DecryptedSize(max).unwrap(), 1 << 48);
    assert_eq!(root(&DecryptedSize(max + 1).unwrap_err()), ErrCiphertextTooLarge);
    for n in [1u64, 65535, 65536, 65537, 1 << 20, (1 << 48) - 1] {
        assert_eq!(DecryptedSize(EncryptedSize(n).unwrap()).unwrap(), n);
    }
}

#[test]
fn buffer_helpers_append_to_the_destination() {
    let ct = EncryptBuffer(Some(b"head".to_vec()), b"payload", cfg(V20, AES_GCM)).unwrap();
    assert_eq!(&ct[..4], b"head");
    let plain = DecryptBuffer(b"pre-".to_vec(), &ct[4..], open_cfg()).unwrap();
    assert_eq!(plain, b"pre-payload");
    let from_none = DecryptBuffer(None::<Vec<u8>>, &ct[4..], open_cfg()).unwrap();
    assert_eq!(from_none, b"payload");
    let from_vec_source = DecryptBuffer(Vec::new(), &ct[4..], open_cfg()).unwrap();
    assert_eq!(from_vec_source, b"payload");
}

#[test]
fn one_shot_functions_report_the_byte_count() {
    let plain = data(100000);
    let mut ct = TestWriter::default();
    let n = Encrypt(&mut ct, &mut Src::new(&plain), cfg(V20, AES_GCM)).unwrap();
    assert_eq!(n, ct.out.len() as u64);
    let mut back = TestWriter::default();
    let m = Decrypt(&mut back, &mut Src::new(&ct.out), open_cfg()).unwrap();
    assert_eq!((m, back.out), (100000, plain));
}

#[test]
fn one_shot_functions_surface_reader_and_writer_failures() {
    let mut sink = TestWriter::default();
    let e = Encrypt(&mut sink, &mut Src::failing(&data(10)), cfg(V20, AES_GCM)).unwrap_err();
    assert_eq!(e.downcast_ref::<std::io::Error>().unwrap().to_string(), "boom");
    let mut w = TestWriter { fail_write: true, ..Default::default() };
    let e = Encrypt(&mut w, &mut Src::new(&data(10)), cfg(V20, AES_GCM)).unwrap_err();
    assert_eq!(e.downcast_ref::<std::io::Error>().unwrap().to_string(), "disk full");
    let ct = seal(cfg(V20, AES_GCM), &data(10));
    let e = Decrypt(&mut w, &mut Src::new(&ct), open_cfg()).unwrap_err();
    assert_eq!(e.downcast_ref::<std::io::Error>().unwrap().to_string(), "disk full");
}

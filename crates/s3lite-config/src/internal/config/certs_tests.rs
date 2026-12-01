use base64::Engine as _;
use s3lite_kernel::pkg::envname;

use super::*;
use crate::fixtures::{EnvOverride, FixtureFile};

const LEAF_CERT: &[u8] = include_bytes!("../../../tests/fixtures/leaf.crt");
const ROOT_CERT: &[u8] = include_bytes!("../../../tests/fixtures/ca.crt");
const LEAF_KEY: &[u8] = include_bytes!("../../../tests/fixtures/leaf.p8");
const PASSPHRASE: &str = "fixture-passphrase";

// OpenSSL CBC output for the fixture key DER and passphrase using the legacy PEM MD5 derivation.
const LEGACY_KEYS: &[(&str, &str, &str)] = &[
    (
        "DES-CBC",
        "0001020304050607",
        concat!(
            "AXz28WLj5biV6+4w4+x+gGM/ZWc5S23D7nzDRCvQEpRpdww0CLyu5I1vGUqNGzjwwwZ3N3dE",
            "ecqjn3vfmtqD4v2N/tJxOkXVoIJL22sN472fLE/mnQCsQ7Q69oli0A3Jb89X5dHRtEjFV7Af",
            "6cJwWWf8e+SuxfMB9Pw/RFXGrAqjxyGCDtNxFmxNxZc6n3MT",
        ),
    ),
    (
        "DES-EDE3-CBC",
        "0001020304050607",
        concat!(
            "GJDi4XuJhzWa/ziTFWn6WadzKzvMVXBvcnSDGsNgM+qH1Ftf87vD5IC+ivIF5Hm4ijvdUrWu",
            "F+XOUe1ENpsebn/RSCwelMjY4KhTcrPELhP6UCO2p+Mixv5VnSntcEqNeB9+6OFPmbgxpnhE",
            "+syhue/PCt3iDJ32JHPa26SD8fBuoVGffIVIVJcxhFG3LZhR",
        ),
    ),
    (
        "AES-128-CBC",
        "000102030405060708090A0B0C0D0E0F",
        concat!(
            "LMJaDBUrq6Tc5uQY1ViIVrK2M5odu7eHXuShksA+4so0KQd3YF812oQjYGovvhqD0b4FTZ12",
            "ceP+NTzG/KiJDeqVwlpWPCa+ky1HDqjj78HeQCnnzZT5PBYaMbGbjExgEEBVIFHudTon40QH",
            "tCXzcX+Ny2wlA7MRDyTWu5sTYFaZzrG2BCLNHh4DYM6UYW9J",
        ),
    ),
    (
        "AES-192-CBC",
        "000102030405060708090A0B0C0D0E0F",
        concat!(
            "qhKBumcIMy4LTMrENbMbq9w7QeFW3PyMh5n4r2UwC3cnVTetOCxMY3myRmnrI7soblft8rmz",
            "acYAW/CeAr3Rs214Syd2nr58n6kEX5sQqLPI781aJ2pKtrapKRYRgpHiE28HFuF/XW3G8j2D",
            "u/fjLFAvbJd5YecgDYXZA/8n1601PkFMREiGGbp6M9HveqGT",
        ),
    ),
    (
        "AES-256-CBC",
        "000102030405060708090A0B0C0D0E0F",
        concat!(
            "B4QbLcXcjXEZdMLvWnFdaJwSdLtrgYpxzO+imVuFv3RRarSWd2G6wMSbdwyGzpD2smmWJ0S/",
            "CCUjOe8svHujLJYNINtrSBEpBOliDvriaVYPRqmpbYL2huPsFnI70BFwa0y5+InhNkFBXZOC",
            "IQz2RtB35NllcN/19k/QSDkMGfnp1yCYgLEvUJfYoepRrf8d",
        ),
    ),
];

fn encrypted_key(mode: &str, iv: &str, ciphertext: &str) -> pem::Pem {
    let ciphertext = base64::engine::general_purpose::STANDARD.decode(ciphertext).unwrap();
    let mut block = pem::Pem::new("PRIVATE KEY", ciphertext);
    block.headers_mut().add("Proc-Type", "4,ENCRYPTED").unwrap();
    block.headers_mut().add("DEK-Info", &format!("{mode},{iv}")).unwrap();
    block
}

#[test]
fn certificate_chain_preserves_the_order_of_pem_blocks() {
    let chain = FixtureFile::new(&[b" \n".as_slice(), LEAF_CERT, ROOT_CERT, b"\n "].concat());
    let certificates = parse_public_cert_file(chain.path()).unwrap();
    assert_eq!(certificates.len(), 2);
    assert_eq!(certificates[0], pem::parse(LEAF_CERT).unwrap().contents());
    assert_eq!(certificates[1], pem::parse(ROOT_CERT).unwrap().contents());

    let mut certificate = pem::parse(LEAF_CERT).unwrap();
    certificate.headers_mut().add("Comment", "legacy certificate metadata").unwrap();
    let file = FixtureFile::new(pem::encode(&certificate).as_bytes());
    assert_eq!(parse_public_cert_file(file.path()).unwrap(), [certificate.contents()]);
}

#[test]
fn certificate_files_report_empty_incomplete_and_invalid_blocks() {
    for (data, diagnostic) in [
        (b"\xff\xfe\0\0".as_slice(), "Could not read PEM block"),
        (b" \n\t".as_slice(), "Empty public certificate file"),
        (b"contents of a mistaken config file", "Could not read PEM block"),
        (b"-----BEGIN CERTIFICATE-----\nAA==\n", "Could not read PEM block"),
        (b"-----BEGIN CERTIFICATE-----\nAA==\n-----END CERTIFICATE", "Could not read PEM block"),
        (b"-----BEGIN CERTIFICATE-----\n@#\n-----END CERTIFICATE-----\n", "Could not read PEM block"),
        (b"-----BEGIN CERTIFICATE-----\nAA==\n-----END CERTIFICATE-----\n", "Failed to parse"),
    ] {
        let file = FixtureFile::new(data);
        let error = parse_public_cert_file(file.path()).unwrap_err().to_string();
        assert!(error.contains(diagnostic), "{error}");
        assert!(error.contains(file.path()));
    }
    let fixture = FixtureFile::new(ROOT_CERT);
    let missing = format!("{}-missing", fixture.path());
    let error = parse_public_cert_file(&missing).unwrap_err();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);
}

#[test]
fn key_pair_reads_plain_pem_and_rejects_trailing_key_content() {
    let cert = FixtureFile::new(LEAF_CERT);
    let key = FixtureFile::new(LEAF_KEY.trim_ascii_end());
    let loaded = load_x509_key_pair(cert.path(), key.path()).unwrap();
    assert_eq!(loaded.certificate[0].as_ref(), pem::parse(LEAF_CERT).unwrap().contents());
    assert_eq!(loaded.private_key.unwrap().secret_der(), pem::parse(LEAF_KEY).unwrap().contents());

    let trailing = FixtureFile::new(&[LEAF_KEY, b"\nunrelated config data"].concat());
    let unreadable = FixtureFile::new(b"path mistakenly points to config text");
    let unsupported = FixtureFile::new(ROOT_CERT);
    let broken_key = FixtureFile::new(b"-----BEGIN PRIVATE KEY-----\n!\n-----END PRIVATE KEY-----\n");
    let broken_certificate = FixtureFile::new(b"-----BEGIN CERTIFICATE-----\n!\n-----END CERTIFICATE-----\n");
    for (cert, key, diagnostic) in [
        (cert.path(), trailing.path(), "contains additional data"),
        (cert.path(), unreadable.path(), "private key is not readable"),
        (cert.path(), unsupported.path(), "PEM data in key input"),
        (unreadable.path(), key.path(), "PEM data in certificate input"),
        (cert.path(), broken_key.path(), "base64"),
        (broken_certificate.path(), key.path(), "base64"),
    ] {
        let error = load_x509_key_pair(cert, key).err().expect("invalid PEM pair").to_string();
        assert!(error.contains(diagnostic), "{error}");
    }
    let missing = format!("{}-missing", cert.path());
    for (cert, key, missing_part) in [(&*missing, key.path(), "public key"), (cert.path(), &*missing, "private key")] {
        let error = load_x509_key_pair(cert, key).err().expect("missing PEM file").to_string();
        assert!(error.starts_with(&format!("Unable to read the {missing_part}:")), "{error}");
    }
}

#[test]
fn legacy_cbc_modes_decrypt_to_the_original_private_key_bytes() {
    let expected = pem::parse(LEAF_KEY).unwrap();
    for &(mode, iv, ciphertext) in LEGACY_KEYS {
        let block = encrypted_key(mode, iv, ciphertext);
        assert_eq!(decrypt_legacy_pem(&block, PASSPHRASE.as_bytes()).unwrap(), expected.contents(), "{mode}");
    }
}

#[test]
fn encrypted_key_file_uses_the_configured_password() {
    let _environment = crate::pkg::env::lock_set_env();
    let _password = EnvOverride::hide(ENV_CERT_PASSWORD);
    let _minio_alias = EnvOverride::hide("MINIO_CERT_PASSWD");
    let _silo_alias = EnvOverride::hide("SILO_CERT_PASSWD");
    let &(mode, iv, ciphertext) = LEGACY_KEYS.last().unwrap();
    let key = FixtureFile::new(pem::encode(&encrypted_key(mode, iv, ciphertext)).as_bytes());
    let cert = FixtureFile::new(LEAF_CERT);
    let error = load_x509_key_pair(cert.path(), key.path()).err().unwrap();
    assert_eq!(error.to_string(), "Missing TLS password");

    envname::override_var(ENV_CERT_PASSWORD, Some("wrong-passphrase"));
    let error = load_x509_key_pair(cert.path(), key.path()).err().unwrap();
    let message = error.downcast_ref::<Err>().unwrap();
    assert!(message.msg.contains("Unable to decrypt the private key"));
    assert_eq!(message.detail, "x509: decryption password incorrect");

    envname::override_var(ENV_CERT_PASSWORD, Some(PASSPHRASE));
    let loaded = load_x509_key_pair(cert.path(), key.path()).unwrap();
    assert_eq!(loaded.private_key.unwrap().secret_der(), pem::parse(LEAF_KEY).unwrap().contents());
}

#[test]
fn encrypted_key_file_with_malformed_pem_reports_unreadable_key() {
    let _environment = crate::pkg::env::lock_set_env();
    let _password = EnvOverride::set(ENV_CERT_PASSWORD, PASSPHRASE);
    let cert = FixtureFile::new(LEAF_CERT);
    let corrupt = FixtureFile::new(
        concat!(
            "-----BEGIN PRIVATE KEY-----\n",
            "DEK-Info: AES-256-CBC,000102030405060708090A0B0C0D0E0F\n\n",
            "!\n-----END PRIVATE KEY-----\n",
        )
        .as_bytes(),
    );
    assert!(
        load_x509_key_pair(cert.path(), corrupt.path())
            .err()
            .unwrap()
            .to_string()
            .contains("private key is not readable")
    );
}

#[test]
fn legacy_pem_reports_malformed_cipher_headers_and_truncated_ciphertext() {
    let password = PASSPHRASE.as_bytes();
    let mut key = pem::Pem::new("PRIVATE KEY", vec![1; 15]);
    assert_eq!(decrypt_legacy_pem(&key, password).unwrap_err().to_string(), "x509: no DEK-Info header in block");
    for (header, diagnostic) in [
        ("AES-128-CBC", "malformed DEK-Info"),
        ("AES-512-CBC,00", "unknown encryption mode"),
        ("AES-128-CBC,invalid", "malformed IV"),
        ("AES-128-CBC,00", "incorrect IV size"),
        ("AES-128-CBC,000102030405060708090A0B0C0D0E0F", "not a multiple of the block size"),
    ] {
        let mut fixture = key.clone();
        fixture.headers_mut().add("DEK-Info", header).unwrap();
        let error = decrypt_legacy_pem(&fixture, password).unwrap_err().to_string();
        assert!(error.contains(diagnostic), "{error}");
    }
    key = pem::Pem::new("PRIVATE KEY", Vec::new());
    key.headers_mut().add("DEK-Info", "AES-128-CBC,000102030405060708090A0B0C0D0E0F").unwrap();
    assert_eq!(decrypt_legacy_pem(&key, password).unwrap_err().to_string(), "x509: decryption password incorrect");
}

#[test]
fn legacy_pem_rejects_corrupted_padding_even_when_the_length_byte_is_valid() {
    let &(mode, iv, ciphertext) = LEGACY_KEYS.last().unwrap();
    let mut corrupted = base64::engine::general_purpose::STANDARD.decode(ciphertext).unwrap();
    // Damage the second-to-last padding byte of the decrypted key through the preceding CBC block.
    let byte = corrupted.len() - 16 - 2;
    corrupted[byte] ^= 1;
    let encoded = base64::engine::general_purpose::STANDARD.encode(corrupted);
    let key = encrypted_key(mode, iv, &encoded);
    assert_eq!(
        decrypt_legacy_pem(&key, PASSPHRASE.as_bytes()).unwrap_err().to_string(),
        "x509: decryption password incorrect"
    );
}

#[test]
fn client_certificate_settings_require_both_paths_or_neither() {
    ensure_cert_and_key("", "").unwrap();
    ensure_cert_and_key("client.crt", "client.key").unwrap();
    for (cert, key) in [("client.crt", ""), ("", "client.key")] {
        assert_eq!(ensure_cert_and_key(cert, key).unwrap_err().to_string(), "cert and key must be specified as a pair");
    }
}

//! TLS material: public certificate chains, key pairs (plain and legacy-encrypted PEM) and the certificate text.
use crate::common::{clean, env_with, scratch};
use cbc::cipher::block_padding::{NoPadding, Pkcs7};
use cbc::cipher::{BlockModeEncrypt, KeyIvInit};
use md5::{Digest, Md5};
use s3lite_config::internal::config as cfg;
use std::path::PathBuf;

fn fixture(name: &str) -> String {
    format!("{}/tests/fixtures/{}", env!("CARGO_MANIFEST_DIR"), name)
}

fn write(directory: &PathBuf, name: &str, data: &str) -> String {
    let test_directory = directory.join(name);
    std::fs::write(&test_directory, data).unwrap();
    test_directory.to_string_lossy().to_string()
}

/// The error text of a key pair that must not load (TlsCertificate has no Debug, so unwrap_err is not available).
fn fails(cert: &str, key: &str) -> String {
    match cfg::load_x509_key_pair(cert, key) {
        Ok(_) => panic!("{cert} + {key} should not load"),
        Err(error) => error.to_string(),
    }
}

fn read(name: &str) -> String {
    std::fs::read_to_string(fixture(name)).unwrap()
}

// `openssl genrsa -traditional -aes128 -passout pass:secret 512`
const ENCRYPTED_KEY: &str = "-----BEGIN RSA PRIVATE KEY-----
Proc-Type: 4,ENCRYPTED
DEK-Info: AES-128-CBC,60A73832B6FEE0A64C18707B07FB14EB

keUgY0niTJQPD5UwF+YwL0sOVg/y6CAyfTZnJdrnejP3AnaiMRr3cyJNqAJvEOm2
+azUA0hZEbcDLMytajMBsD4IxGaUpZNdOjo7UAiTZxTnSgIkBNy8D/Mtn5iiQr8M
P2+uNEkH88uB5SU73XUoI3k3uJFzY1nBR0iVjPl3i1ydlKtxPa+uY1U6GFQ3m68u
tPg9GBg/fLmu1oeohZdzUPEegj0kkWW8vAYZCoR46uMh6P1cuQZYa1e5gWAcn4/2
kXVt5sSuzByNS9dOsHO2Dsr/pwfoez8gghmZHVBZhbJjjqIdmp1Bt3FF/FURAMSH
Fz9dIfYKAD+GGHZENtJthZrO+GQgp9F8dMozn1CcjJGVyJJvkjYtWmiTYRjnoZtx
XhO5ltr4DLg7QLJ57PqPfqFk4IQiDlbN39FBB2Bx/80=
-----END RSA PRIVATE KEY-----
";

#[test]
fn decrypts_an_openssl_encrypted_key() {
    use sha2::Digest as _;
    let block = pem::parse(ENCRYPTED_KEY).unwrap();
    let der = cfg::decrypt_legacy_pem(&block, b"secret").unwrap();
    assert_eq!(der.len(), 318);
    assert_eq!(hex::encode(sha2::Sha256::digest(&der)), "eede6c2b0dd56e47409126d5d4d2241bd28d896fa851f11d1f8344ed05964848");
    assert!(cfg::decrypt_legacy_pem(&block, b"wrong password").is_err());
}

/// The key the way OpenSSL derives it from a password (EVP_BytesToKey with MD5, salt = first 8 IV bytes).
fn derive_legacy_key(mode: &str, password: &[u8], iv: &[u8]) -> Vec<u8> {
    let key_len = match mode {
        "DES-CBC" => 8,
        "DES-EDE3-CBC" | "AES-192-CBC" => 24,
        "AES-128-CBC" => 16,
        _ => 32,
    };
    let mut key = Vec::new();
    let mut digest = Vec::new();
    while key.len() < key_len {
        let mut md5 = Md5::new();
        md5.update(&digest);
        md5.update(password);
        md5.update(&iv[..8]);
        digest = md5.finalize().to_vec();
        key.extend_from_slice(&digest);
    }
    key.truncate(key_len);
    key
}

/// CBC encryption of `plain` with the cipher of the DEK-Info `mode`, PKCS#7 padded or (`pad` false) not padded at all.
fn encrypt_with_mode(mode: &str, key: &[u8], iv: &[u8], plain: &[u8], pad: bool) -> Vec<u8> {
    macro_rules! go {
        ($c:ty) => {{
            let encryptor = cbc::Encryptor::<$c>::new_from_slices(key, iv).unwrap();
            if pad {
                encryptor.encrypt_padded_vec::<Pkcs7>(plain)
            } else {
                let mut buffer = plain.to_vec();
                let n = buffer.len();
                encryptor.encrypt_padded::<NoPadding>(&mut buffer, n).unwrap().to_vec()
            }
        }};
    }
    match mode {
        "DES-CBC" => go!(des::Des),
        "DES-EDE3-CBC" => go!(des::TdesEde3),
        "AES-128-CBC" => go!(aes::Aes128),
        "AES-192-CBC" => go!(aes::Aes192),
        _ => go!(aes::Aes256),
    }
}

/// Encrypts `plain` the way OpenSSL's PEM_write does (EVP_BytesToKey with MD5, salt = first 8 IV bytes, PKCS#7).
fn encrypt_block(mode: &str, password: &[u8], iv: &[u8], plain: &[u8], pad: bool) -> pem::Pem {
    let key = derive_legacy_key(mode, password, iv);
    let mut block = pem::Pem::new("TEST KEY", encrypt_with_mode(mode, &key, iv, plain, pad));
    block.headers_mut().add("DEK-Info", &format!("{},{}", mode, hex::encode_upper(iv))).unwrap();
    block
}

#[test]
fn every_legacy_cipher_round_trips() {
    let plain = b"the private key material in DER form";
    for (mode, iv_len) in [("DES-CBC", 8), ("DES-EDE3-CBC", 8), ("AES-128-CBC", 16), ("AES-192-CBC", 16), ("AES-256-CBC", 16)] {
        let iv: Vec<u8> = (0..iv_len).map(|i| i as u8 + 1).collect();
        let block = encrypt_block(mode, b"pass", &iv, plain, true);
        assert_eq!(cfg::decrypt_legacy_pem(&block, b"pass").unwrap(), plain, "{mode}");
        assert!(cfg::decrypt_legacy_pem(&block, b"other").is_err(), "{mode}: a wrong password is detected by the padding");
    }
}

/// Plaintext that ends in a bad PKCS#7 padding is rejected after a successful block decryption.
fn assert_bad_padding_is_rejected(iv: &[u8]) {
    // plaintext ending in a pad byte of 0 or larger than the block is not valid PKCS#7
    for tail in [0u8, 200u8] {
        let mut plain = vec![7u8; 15];
        plain.push(tail);
        let block = encrypt_block("AES-128-CBC", b"p", iv, &plain, false);
        assert!(cfg::decrypt_legacy_pem(&block, b"p").unwrap_err().to_string().contains("password incorrect"), "tail {tail}");
    }
    // a pad count whose bytes do not all match
    let mut plain = vec![7u8; 14];
    plain.extend_from_slice(&[3, 2]);
    let block = encrypt_block("AES-128-CBC", b"p", iv, &plain, false);
    assert!(cfg::decrypt_legacy_pem(&block, b"p").is_err());
}

#[test]
fn legacy_decryption_rejects_malformed_blocks() {
    let iv: Vec<u8> = (1..=16).collect();
    let good = encrypt_block("AES-128-CBC", b"p", &iv, b"0123456789abcdef!", true);
    let mut no_dek = pem::Pem::new("TEST KEY", good.contents().to_vec());
    assert!(cfg::decrypt_legacy_pem(&no_dek, b"p").unwrap_err().to_string().contains("no DEK-Info"));
    no_dek.headers_mut().add("DEK-Info", "AES-128-CBC").unwrap();
    assert!(cfg::decrypt_legacy_pem(&no_dek, b"p").unwrap_err().to_string().contains("malformed DEK-Info"));
    let with_dek = |value: &str, data: Vec<u8>| {
        let mut test_pem = pem::Pem::new("TEST KEY", data);
        test_pem.headers_mut().add("DEK-Info", value).unwrap();
        test_pem
    };
    let data = good.contents().to_vec();
    let cases: Vec<(pem::Pem, &str)> = vec![
        (with_dek("ROT13,0011", data.clone()), "unknown encryption mode"),
        (with_dek("AES-128-CBC,zz", data.clone()), "malformed IV"),
        (with_dek("AES-128-CBC,0011", data.clone()), "incorrect IV size"),
        (with_dek(&format!("AES-128-CBC,{}", hex::encode(&iv)), data[..data.len() - 1].to_vec()), "not a multiple of the block size"),
        (with_dek(&format!("AES-128-CBC,{}", hex::encode(&iv)), Vec::new()), "password incorrect"),
    ];
    for (block, want) in cases {
        let error = cfg::decrypt_legacy_pem(&block, b"p").unwrap_err().to_string();
        assert!(error.contains(want), "{want}: {error}");
    }
    assert_bad_padding_is_rejected(&iv);
}

#[test]
fn public_cert_chain_parses() {
    let directory = scratch("certs_chain");
    let one = cfg::parse_public_cert_file(&fixture("leaf.crt")).unwrap();
    assert_eq!(one.len(), 1);
    let chain = write(&directory, "chain.pem", &format!("\n  {}\n{}\n\n", read("leaf.crt"), read("ca.crt")));
    let two = cfg::parse_public_cert_file(&chain).unwrap();
    assert_eq!(two.len(), 2);
    assert_eq!(two[0], one[0]);
    // the DER bytes parse as certificates and describe themselves
    let text = cfg::certificate_text(&two[1]);
    assert!(text.contains("Certificate:") && text.contains("CN=s3lite test ca"), "{text}");
}

#[test]
fn public_cert_chain_failures() {
    let directory = scratch("certs_bad");
    let _e = clean();
    let missing = cfg::parse_public_cert_file(&directory.join("absent.pem").to_string_lossy()).unwrap_err();
    assert!(missing.downcast_ref::<std::io::Error>().is_some());
    let empty = write(&directory, "empty.pem", "   \n");
    assert!(cfg::parse_public_cert_file(&empty).unwrap_err().to_string().contains("Empty public certificate file"));
    let junk = write(&directory, "junk.pem", "this is not pem at all");
    assert!(cfg::parse_public_cert_file(&junk).unwrap_err().to_string().contains("Could not read PEM block"));
    let not_cert = write(&directory, "notcert.pem", "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n");
    assert!(cfg::parse_public_cert_file(&not_cert).unwrap_err().to_string().contains("Failed to parse"));
    let bad_b64 = write(&directory, "b64.pem", "-----BEGIN CERTIFICATE-----\n!!!!\n-----END CERTIFICATE-----\n");
    assert!(cfg::parse_public_cert_file(&bad_b64).is_err());
    let invalid_utf8 = directory.join("bin.pem");
    std::fs::write(&invalid_utf8, [0xffu8, 0xfe, 0xfd]).unwrap();
    assert!(cfg::parse_public_cert_file(&invalid_utf8.to_string_lossy()).is_err());
}

#[test]
fn pem_blocks_with_headers_and_a_dos_ending_are_read() {
    let directory = scratch("certs_hdr");
    let cert = read("leaf.crt").replace("-----BEGIN CERTIFICATE-----\n", "-----BEGIN CERTIFICATE-----\nNote: header line\n");
    let test_write = write(&directory, "hdr.pem", &cert);
    assert_eq!(cfg::parse_public_cert_file(&test_write).unwrap().len(), 1);
    // an END marker without a newline after it (end of file, no trailing newline)
    let test_write = write(&directory, "nonl.pem", read("leaf.crt").trim_end());
    assert_eq!(cfg::parse_public_cert_file(&test_write).unwrap().len(), 1);
    // a missing END marker
    let test_write = write(&directory, "noend.pem", "-----BEGIN CERTIFICATE-----\nAAAA\n");
    assert!(cfg::parse_public_cert_file(&test_write).is_err());
}

#[test]
fn key_pair_loads_a_plain_key() {
    let _e = clean();
    let pair = cfg::load_x509_key_pair(&fixture("leaf.crt"), &fixture("leaf.p8")).unwrap();
    assert_eq!(pair.certificate.len(), 1);
    assert!(pair.private_key.is_some());
}

#[test]
fn key_pair_loads_a_legacy_encrypted_key_with_the_password_env() {
    let directory = scratch("certs_enc");
    let key = write(&directory, "enc.key", ENCRYPTED_KEY);
    let _e = env_with(&[("S3LITE_CERT_PASSWD", "secret")]);
    let pair = cfg::load_x509_key_pair(&fixture("leaf.crt"), &key).unwrap();
    assert!(pair.private_key.is_some());
    drop(_e);
    let _e = env_with(&[("S3LITE_CERT_PASSWD", "wrong")]);
    let error = fails(&fixture("leaf.crt"), &key);
    assert!(error.contains("Wrong") || error.contains("password"), "{error}");
    drop(_e);
    let _e = clean();
    let error = fails(&fixture("leaf.crt"), &key);
    assert!(error.to_lowercase().contains("password"), "{error}");
}

#[test]
fn key_pair_failures() {
    let directory = scratch("certs_pair");
    let _e = env_with(&[("S3LITE_CERT_PASSWD", "pw")]);
    let absent = directory.join("absent").to_string_lossy().to_string();
    let error = fails(&absent, &fixture("leaf.p8"));
    assert!(error.contains("Unable to read the public key"), "{error}");
    let error = fails(&fixture("leaf.crt"), &absent);
    assert!(error.contains("Unable to read the private key"), "{error}");
    let trailing = write(&directory, "trailing.key", &format!("{}extra data\n", read("leaf.p8")));
    assert!(fails(&fixture("leaf.crt"), &trailing).contains("additional data"));
    let no_pem = write(&directory, "nopem.key", "not a key");
    assert!(fails(&fixture("leaf.crt"), &no_pem).contains("not readable"));
    // a DEK-Info marker inside something pem cannot parse
    let fake = write(&directory, "fake.key", "DEK-Info: x\n-----END RSA PRIVATE KEY-----\n");
    assert!(cfg::load_x509_key_pair(&fixture("leaf.crt"), &fake).is_err());
    let no_cert = write(&directory, "nocert.pem", "nothing here");
    assert!(fails(&no_cert, &fixture("leaf.p8")).contains("certificate input"));
    let bad_cert = write(&directory, "badcert.pem", "-----BEGIN CERTIFICATE-----\n!!!!\n-----END CERTIFICATE-----\n");
    assert!(cfg::load_x509_key_pair(&bad_cert, &fixture("leaf.p8")).is_err());
    // a certificate where the key should be: PEM present, no private key in it
    let error = fails(&fixture("leaf.crt"), &fixture("ca.crt"));
    assert!(error.contains("failed to find any PEM data in key input"), "{error}");
    let bad_key = write(&directory, "badkey.key", "-----BEGIN PRIVATE KEY-----\n!!!!\n-----END PRIVATE KEY-----\n");
    assert!(cfg::load_x509_key_pair(&fixture("leaf.crt"), &bad_key).is_err());
}

#[test]
fn legacy_encrypted_key_that_decrypts_to_nothing_valid() {
    // DEK-Info present and pem-parsable, but the cipher name is unknown
    let directory = scratch("certs_unknown");
    let _e = env_with(&[("S3LITE_CERT_PASSWD", "secret")]);
    let body = ENCRYPTED_KEY.replace("AES-128-CBC", "ROT13");
    let key = write(&directory, "rot.key", &body);
    assert!(cfg::load_x509_key_pair(&fixture("leaf.crt"), &key).is_err());
}

#[test]
fn cert_and_key_must_come_as_a_pair() {
    cfg::ensure_cert_and_key("", "").unwrap();
    cfg::ensure_cert_and_key("c", "k").unwrap();
    assert!(cfg::ensure_cert_and_key("c", "").is_err());
    assert!(cfg::ensure_cert_and_key("", "k").is_err());
    assert_eq!(cfg::ENV_CERT_PASSWORD, "S3LITE_CERT_PASSWD");
}

#[test]
fn certificate_text_prints_every_name_attribute() {
    let der = cfg::parse_public_cert_file(&fixture("names.crt")).unwrap().remove(0);
    let text = cfg::certificate_text(&der);
    for want in ["C=US", "ST=California", "O=Test Org", "OU=Unit", "CN=names.test", "emailAddress=ops@example.test", "Springfield", "Not Before", "Not After", "GMT"] {
        // L is not one of the names the printer knows: it prints the OID
        let want = if want == "Springfield" { "UnknownOID=2.5.4.7" } else { want };
        assert!(text.contains(want), "{want} in {text}");
    }
    assert!(text.contains("UnknownOID=0.9.2342.19200300.100.1.25"), "domainComponent is not a known name: {text}");
    assert_eq!(cfg::certificate_text(b"not a certificate"), "");
}

#[test]
fn print_name_returns_the_attribute_values() {
    use x509_parser::prelude::*;
    let der = cfg::parse_public_cert_file(&fixture("leaf.crt")).unwrap().remove(0);
    let (_, cert) = parse_x509_certificate(&der).unwrap();
    let mut buffer = String::new();
    let values = cfg::print_name(cert.subject(), &mut buffer);
    assert!(!values.is_empty());
    assert_eq!(buffer, format!("{}\n", values.join(", ")));
    let mut none = String::new();
    let empty = cfg::print_name(&X509Name::new(vec![], &[]), &mut none);
    assert!(empty.is_empty() && none.is_empty());
    assert_eq!(cfg::OID_EMAIL_ADDRESS, [1, 2, 840, 113549, 1, 9, 1]);
}

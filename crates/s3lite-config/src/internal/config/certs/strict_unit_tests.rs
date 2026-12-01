use super::*;
use crate::internal::config::Err as ConfigError;
use std::cell::RefCell;
use std::collections::HashMap;

const LEAF: &[u8] = include_bytes!("../../../../tests/fixtures/leaf.crt");
const CA: &[u8] = include_bytes!("../../../../tests/fixtures/ca.crt");
const KEY: &[u8] = include_bytes!("../../../../tests/fixtures/leaf.p8");

#[derive(Default)]
struct Memory {
    files: HashMap<String, Vec<u8>>,
    calls: RefCell<Vec<String>>,
    password: String,
}

impl Memory {
    fn read(&self, name: &str) -> std::io::Result<Vec<u8>> {
        self.calls.borrow_mut().push(name.to_owned());
        self.files.get(name).cloned().ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))
    }

    fn env_value(&self, name: &str, default: &str) -> String {
        assert_eq!(name, ENV_CERT_PASSWORD);
        assert_eq!(default, "");
        self.calls.borrow_mut().push(name.to_owned());
        self.password.clone()
    }

    fn public_cert(&self, name: &str) -> Result<Vec<Vec<u8>>> {
        parse_public_cert_file_from(name, &|path| self.read(path))
    }

    fn key_pair(&self, cert: &str, key: &str) -> Result<TlsCertificate> {
        load_x509_key_pair_from(cert, key, &|path| self.read(path), &|name, default| self.env_value(name, default))
    }

    fn key_pair_error(&self, cert: &str, key: &str) -> ConfigError {
        self.key_pair(cert, key).err().expect("invalid key pair").downcast().unwrap()
    }

    fn file(&mut self, name: &str, bytes: impl Into<Vec<u8>>) {
        self.files.insert(name.to_owned(), bytes.into());
    }

    fn calls(&self, expected: &[&str]) {
        assert_eq!(std::mem::take(&mut *self.calls.borrow_mut()), expected);
    }
}

#[test]
fn public_certificate_read_accepts_a_chain_and_preserves_input_errors() {
    let mut memory = Memory::default();
    let expected = [
        CertificateDer::from_pem_slice(LEAF).unwrap().to_vec(),
        CertificateDer::from_pem_slice(CA).unwrap().to_vec(),
    ];
    let with_header = String::from_utf8(LEAF.to_vec()).unwrap()
        .replace("-----BEGIN CERTIFICATE-----\n", "-----BEGIN CERTIFICATE-----\nLocal: header\n");
    memory.file("chain", [b" \n", with_header.as_bytes(), b"\n", CA, b" \n"].concat());
    assert_eq!(memory.public_cert("chain").unwrap(), expected);

    let missing = memory.public_cert("missing").unwrap_err();
    assert_eq!(missing.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);
    for (data, message) in [
        (b"   ".as_slice(), "Empty public certificate file"),
        (b"not PEM".as_slice(), "Could not read PEM block"),
        (b"-----BEGIN CERTIFICATE-----\nAAAA\n".as_slice(), "Could not read PEM block"),
        (b"-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE".as_slice(), "Could not read PEM block"),
        (b"-----BEGIN CERTIFICATE-----\n!!!!\n-----END CERTIFICATE-----".as_slice(), "Could not read PEM block"),
        (b"-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----".as_slice(), "Failed to parse"),
        (&[0xff, 0xfe], "Could not read PEM block"),
    ] {
        memory.file("bad", data);
        let error = memory.public_cert("bad").unwrap_err();
        assert!(error.is::<ConfigError>());
        assert!(error.to_string().contains(message), "{error}");
    }
    memory.calls(&["chain", "missing", "bad", "bad", "bad", "bad", "bad", "bad", "bad"]);
}

#[test]
fn key_pair_reads_public_then_private_and_validates_both_pem_inputs() {
    let mut memory = Memory::default();
    memory.file("public", LEAF);
    memory.file("private", KEY);
    let pair = memory.key_pair("public", "private").unwrap();
    assert_eq!(pair.certificate, [CertificateDer::from_pem_slice(LEAF).unwrap()]);
    assert!(pair.private_key.is_some());
    memory.calls(&["public", "private"]);

    assert!(memory.key_pair_error("missing", "private").msg.contains("Unable to read the public key"));
    memory.calls(&["missing"]);
    assert!(memory.key_pair_error("public", "missing").msg.contains("Unable to read the private key"));
    memory.calls(&["public", "missing"]);

    for (key, expected) in [
        (b"not PEM".to_vec(), "not readable"),
        ([KEY, b"trailing text"].concat(), "additional data"),
        (LEAF.to_vec(), "failed to find any pem data in key input"),
        (b"-----BEGIN PRIVATE KEY----\nAAAA\n-----END PRIVATE KEY-----".to_vec(), "illegal"),
    ] {
        memory.file("bad", key);
        let error = memory.key_pair_error("public", "bad");
        assert!(error.msg.to_lowercase().contains(expected), "{error}");
        memory.calls(&["public", "bad"]);
    }
    for (cert, expected) in [
        (b"no certificate".as_slice(), "failed to find any pem data in certificate input"),
        (b"-----BEGIN CERTIFICATE----\nAAAA\n-----END CERTIFICATE-----", "illegal"),
    ] {
        memory.file("bad", cert);
        let error = memory.key_pair_error("bad", "private");
        assert!(error.msg.to_lowercase().contains(expected), "{error}");
        memory.calls(&["bad", "private"]);
    }
    ensure_cert_and_key("", "").unwrap();
    ensure_cert_and_key("public", "private").unwrap();
    for (cert, key) in [("public", ""), ("", "private")] {
        assert_eq!(ensure_cert_and_key(cert, key).unwrap_err().to_string(), "cert and key must be specified as a pair");
    }
}

fn encrypted_key(password: &[u8]) -> Vec<u8> {
    use cbc::cipher::{BlockModeEncrypt, KeyIvInit, block_padding::Pkcs7};
    use md5::Digest;
    // AES-128 legacy PEM uses the first EVP_BytesToKey MD5 block and the IV's first eight bytes as salt.
    let iv = [0x31_u8; 16];
    let key = md5::Md5::digest([password, &iv[..8]].concat());
    let plain = pem::parse(KEY).unwrap();
    let encrypted = cbc::Encryptor::<aes::Aes128>::new_from_slices(&key, &iv).unwrap()
        .encrypt_padded_vec::<Pkcs7>(plain.contents());
    let mut block = pem::Pem::new(plain.tag(), encrypted);
    block.headers_mut().add("DEK-Info", &format!("AES-128-CBC,{}", hex::encode(iv))).unwrap();
    pem::encode(&block).into_bytes()
}

#[test]
fn encrypted_key_asks_for_a_password_only_after_reading_both_inputs() {
    let mut memory = Memory::default();
    memory.file("public", LEAF);
    memory.file("encrypted", encrypted_key(b"unit password"));
    let error = memory.key_pair_error("public", "encrypted");
    assert_eq!(error.msg, "Missing TLS password");
    memory.calls(&["public", "encrypted", ENV_CERT_PASSWORD]);

    memory.password = "another password".to_owned();
    let error = memory.key_pair_error("public", "encrypted");
    assert_eq!(error.msg, "Unable to decrypt the private key using the provided password");
    memory.calls(&["public", "encrypted", ENV_CERT_PASSWORD]);

    memory.password = "unit password".to_owned();
    let pair = memory.key_pair("public", "encrypted").unwrap();
    assert!(
        pair.private_key.unwrap().secret_der() == PrivateKeyDer::from_pem_slice(KEY).unwrap().secret_der(),
        "decrypted key must match the fixture"
    );
    memory.calls(&["public", "encrypted", ENV_CERT_PASSWORD]);

    memory.file("invalid-pem", b"DEK-Info: AES-128-CBC,1234\n-----END PRIVATE KEY-----\n".as_slice());
    assert!(memory.key_pair_error("public", "invalid-pem").msg.contains("not readable"));
    memory.calls(&["public", "invalid-pem", ENV_CERT_PASSWORD]);
}

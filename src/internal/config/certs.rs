//! PORT OF go-src/internal/config/certs.go (114 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::pkg::env;
// extra crates: rustls-pemfile, x509-parser (not in Cargo.toml)
use rustls::pki_types::{CertificateDer, PrivateKeyDer};

/// EnvCertPassword is the environment variable which contains the password used
/// to decrypt the TLS private key. It must be set if the TLS private key is
/// password protected.
pub const EnvCertPassword: &str = "MINIO_CERT_PASSWD";

/// Rust stand-in for Go's `tls.Certificate`: DER cert chain + PKCS8/PKCS1/SEC1 private key.
pub struct TlsCertificate {
    pub Certificate: Vec<CertificateDer<'static>>,
    pub PrivateKey: Option<PrivateKeyDer<'static>>,
}

impl Default for TlsCertificate {
    fn default() -> Self {
        TlsCertificate { Certificate: Vec::new(), PrivateKey: None }
    }
}

/// ParsePublicCertFile - parses public cert into its *x509.Certificate equivalent.
/// TODO(port): returns DER bytes of each certificate (x509.Certificate -> parse with
/// `x509_parser::parse_x509_certificate(&der)` where a parsed form is needed, see CertificateText).
pub fn ParsePublicCertFile(certFile: &str) -> Result<Vec<Vec<u8>>> {
    let mut x509Certs: Vec<Vec<u8>> = Vec::new();
    // Read certificate file.
    let data = std::fs::read(certFile)?;

    // Trimming leading and tailing white spaces.
    let data = data.trim_ascii();

    // Parse all certs in the chain.
    let mut current: &[u8] = data;
    while current.len() > 0 {
        // pem.Decode: first PEM block of any type, plus the rest
        let (pemBytes, rest) = match pemDecode(current) {
            Some(x) => x,
            None => {
                return Err(ErrTLSUnexpectedData(None).Msgf(format!("Could not read PEM block from file {}", certFile)).into());
            }
        };
        current = rest;

        if let Err(err) = x509_parser::parse_x509_certificate(&pemBytes) {
            return Err(ErrTLSUnexpectedData(None).Msgf(format!("Failed to parse `{}`: {}", certFile, err)).into());
        }

        x509Certs.push(pemBytes);
    }

    if x509Certs.len() == 0 {
        return Err(ErrTLSUnexpectedData(None).Msgf(format!("Empty public certificate file {}", certFile)).into());
    }

    Ok(x509Certs)
}

/// Rust helper approximating encoding/pem.Decode: returns (decoded block bytes, rest).
/// TODO(port): block type / headers are dropped.
fn pemDecode(data: &[u8]) -> Option<(Vec<u8>, &[u8])> {
    let s = std::str::from_utf8(data).ok()?;
    let begin = s.find("-----BEGIN ")?;
    let endMarker = "-----END ";
    let endIdx = s[begin..].find(endMarker)? + begin;
    let endLine = s[endIdx..].find("-----\n").map(|i| endIdx + i + 6)
        .or_else(|| s[endIdx + endMarker.len()..].find("-----").map(|i| endIdx + endMarker.len() + i + 5))?;
    let block = &s[begin..endLine];
    let mut lines = block.lines();
    lines.next()?; // BEGIN line
    let mut b64 = String::new();
    for l in lines {
        if l.starts_with("-----END ") {
            break;
        }
        if l.contains(':') {
            continue; // header
        }
        b64.push_str(l.trim());
    }
    use base64::Engine as _;
    let der = base64::engine::general_purpose::STANDARD.decode(b64.as_bytes()).ok()?;
    Some((der, &data[endLine.min(data.len())..]))
}

/// LoadX509KeyPair - load an X509 key pair (private key , certificate)
/// from the provided paths. The private key may be encrypted and is
/// decrypted using the ENV_VAR: MINIO_CERT_PASSWD.
pub fn LoadX509KeyPair(certFile: &str, keyFile: &str) -> Result<TlsCertificate> {
    let certPEMBlock = match std::fs::read(certFile) {
        Ok(b) => b,
        Err(err) => {
            return Err(ErrTLSReadError(None).Msgf(format!("Unable to read the public key: {}", err)).into());
        }
    };
    let mut keyPEMBlock = match std::fs::read(keyFile) {
        Ok(b) => b,
        Err(err) => {
            return Err(ErrTLSReadError(None).Msgf(format!("Unable to read the private key: {}", err)).into());
        }
    };
    let keyStr = String::from_utf8_lossy(&keyPEMBlock).to_string();
    let (keyPresent, rest) = match keyStr.rfind("-----END ") {
        Some(i) => {
            let after = &keyStr[i..];
            let restStart = after.find('\n').map(|n| i + n + 1).unwrap_or(keyStr.len());
            (true, keyStr[restStart..].trim().to_string())
        }
        None => (false, String::new()),
    };
    if rest.len() > 0 {
        return Err(ErrTLSUnexpectedData(None).Msgf("The private key contains additional data".to_string()).into());
    }
    if !keyPresent {
        return Err(ErrTLSUnexpectedData(None).Msgf("The private key is not readable".to_string()).into());
    }
    // x509.IsEncryptedPEMBlock(key): legacy "DEK-Info" header
    if keyStr.contains("DEK-Info:") {
        let password = env::Get(EnvCertPassword, "");
        if password.len() == 0 {
            return Err(ErrTLSNoPassword(None).into());
        }
        // key, _ := pem.Decode(keyPEMBlock); x509.DecryptPEMBlock(key, password)
        let block = match pem::parse(&keyPEMBlock) {
            Ok(b) => b,
            Err(_) => return Err(ErrTLSUnexpectedData(None).Msgf("The private key is not readable".to_string()).into()),
        };
        let decryptedKey = match DecryptLegacyPEM(&block, password.as_bytes()) {
            Ok(k) => k,
            Err(decErr) => return Err(ErrTLSWrongPassword(Some(&decErr)).into()),
        };
        // keyPEMBlock = pem.EncodeToMemory(&pem.Block{Type: key.Type, Bytes: decryptedKey})
        keyPEMBlock = pem::encode(&pem::Pem::new(block.tag(), decryptedKey)).into_bytes();
    }
    // tls.X509KeyPair
    let certs: std::result::Result<Vec<_>, _> = rustls_pemfile::certs(&mut &certPEMBlock[..]).collect();
    let certs = match certs {
        Ok(c) => c,
        Err(err) => return Err(ErrTLSUnexpectedData(None).Msg(&err.to_string()).into()),
    };
    let key = match rustls_pemfile::private_key(&mut &keyPEMBlock[..]) {
        Ok(Some(k)) => k,
        Ok(None) => return Err(ErrTLSUnexpectedData(None).Msg("tls: failed to find any PEM data in key input").into()),
        Err(err) => return Err(ErrTLSUnexpectedData(None).Msg(&err.to_string()).into()),
    };
    if certs.is_empty() {
        return Err(ErrTLSUnexpectedData(None).Msg("tls: failed to find any PEM data in certificate input").into());
    }
    Ok(TlsCertificate { Certificate: certs, PrivateKey: Some(key) })
}

/// DecryptLegacyPEM - x509.DecryptPEMBlock: decrypts a PEM block encrypted according to RFC 1423 ("Proc-Type:
/// 4,ENCRYPTED" / "DEK-Info: <cipher>,<hex iv>") and returns the DER bytes.  Supported ciphers are DES-CBC,
/// DES-EDE3-CBC and AES-128/192/256-CBC; the key is derived with OpenSSL EVP_BytesToKey (MD5, one round).
/// Legacy PEM encryption has no integrity protection: a wrong password is detected through the padding only.
pub fn DecryptLegacyPEM(block: &pem::Pem, password: &[u8]) -> Result<Vec<u8>> {
    use cbc::cipher::block_padding::NoPadding;
    use cbc::cipher::{BlockDecryptMut, KeyIvInit};
    use md5::Digest;
    let dek = block.headers().get("DEK-Info").ok_or_else(|| anyhow!("x509: no DEK-Info header in block"))?;
    let (mode, hexIV) = dek.split_once(',').ok_or_else(|| anyhow!("x509: malformed DEK-Info header"))?;
    let (keySize, blockSize) = match mode {
        "DES-CBC" => (8, 8),
        "DES-EDE3-CBC" => (24, 8),
        "AES-128-CBC" => (16, 16),
        "AES-192-CBC" => (24, 16),
        "AES-256-CBC" => (32, 16),
        _ => return Err(anyhow!("x509: unknown encryption mode")),
    };
    let iv = hex::decode(hexIV.trim()).map_err(|_| anyhow!("x509: malformed IV: {}", hexIV))?;
    if iv.len() != blockSize {
        return Err(anyhow!("x509: incorrect IV size"));
    }
    let data = block.contents();
    if data.len() % blockSize != 0 {
        return Err(anyhow!("x509: encrypted PEM data is not a multiple of the block size"));
    }
    if data.is_empty() {
        return Err(anyhow!("x509: decryption password incorrect"));
    }
    // EVP_BytesToKey(MD5, salt = iv[..8], count = 1)
    let mut key: Vec<u8> = Vec::new();
    let mut digest: Vec<u8> = Vec::new();
    while key.len() < keySize {
        let mut h = md5::Md5::new();
        h.update(&digest);
        h.update(password);
        h.update(&iv[..8]);
        digest = h.finalize().to_vec();
        key.extend_from_slice(&digest);
    }
    key.truncate(keySize);
    let mut buf = data.to_vec();
    macro_rules! dec {
        ($c:ty) => {
            cbc::Decryptor::<$c>::new_from_slices(&key, &iv)
                .map_err(|e| anyhow!("x509: {}", e))?
                .decrypt_padded_mut::<NoPadding>(&mut buf)
                .map(|_| ())
                .map_err(|e| anyhow!("x509: {}", e))?
        };
    }
    match mode {
        "DES-CBC" => dec!(des::Des),
        "DES-EDE3-CBC" => dec!(des::TdesEde3),
        "AES-128-CBC" => dec!(aes::Aes128),
        "AES-192-CBC" => dec!(aes::Aes192),
        _ => dec!(aes::Aes256),
    }
    // PKCS#7-like padding: N bytes of value N
    let last = *buf.last().unwrap() as usize;
    if last == 0 || last > blockSize || last > buf.len() || buf[buf.len() - last..].iter().any(|c| *c as usize != last) {
        return Err(anyhow!("x509: decryption password incorrect"));
    }
    buf.truncate(buf.len() - last);
    Ok(buf)
}

/// EnsureCertAndKey checks if both client certificate and key paths are provided
pub fn EnsureCertAndKey(clientCert: &str, clientKey: &str) -> Result<()> {
    if (clientCert != "" && clientKey == "") || (clientCert == "" && clientKey != "") {
        return Err(anyhow!("cert and key must be specified as a pair"));
    }
    Ok(())
}

#[cfg(test)]
mod legacy_pem_tests {
    use super::*;
    use sha2::Digest;

    // `openssl genrsa -traditional -aes128 -passout pass:secret 512`
    const encryptedKey: &str = r#"-----BEGIN RSA PRIVATE KEY-----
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
"#;

    #[test]
    fn decryptsOpenSSLEncryptedKey() {
        let block = pem::parse(encryptedKey).unwrap();
        assert!(block.headers().get("DEK-Info").is_some());
        let der = DecryptLegacyPEM(&block, b"secret").unwrap();
        assert_eq!(der.len(), 318);
        assert_eq!(hex::encode(sha2::Sha256::digest(&der)), "eede6c2b0dd56e47409126d5d4d2241bd28d896fa851f11d1f8344ed05964848");
        assert!(DecryptLegacyPEM(&block, b"wrong password").is_err());
    }
}

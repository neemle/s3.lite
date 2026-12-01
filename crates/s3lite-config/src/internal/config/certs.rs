//! PORT OF go-src/internal/config/certs.go (114 lines)
#![warn(unused_must_use)]
use rustls::pki_types::pem::PemObject as _;
use crate::internal::config::errors::{
    err_tls_no_password, err_tls_read_error, err_tls_unexpected_data, err_tls_wrong_password,
};
use anyhow::anyhow;
use crate::prelude::Result;

use crate::pkg::env;
// extra crates: x509-parser (not in Cargo.toml)
use rustls::pki_types::{CertificateDer, PrivateKeyDer};

#[cfg(test)]
mod strict_unit_tests;

/// EnvCertPassword is the environment variable which contains the password used
/// to decrypt the TLS private key. It must be set if the TLS private key is
/// password protected.
pub const ENV_CERT_PASSWORD: &str = "S3LITE_CERT_PASSWD";

/// Rust stand-in for Go's `tls.Certificate` (defined in `s3lite-tlskit`).
pub use s3lite_tlskit::TlsCertificate;

/// ParsePublicCertFile - parses public cert into its *x509.Certificate equivalent.
/// TODO(port): returns DER bytes of each certificate (x509.Certificate -> parse with
/// `x509_parser::parse_x509_certificate(&der)` where a parsed form is needed).
pub fn parse_public_cert_file(cert_file: &str) -> Result<Vec<Vec<u8>>> {
    parse_public_cert_file_from(cert_file, &|path| std::fs::read(path))
}

fn parse_public_cert_file_from(cert_file: &str, read: &dyn Fn(&str) -> std::io::Result<Vec<u8>>) -> Result<Vec<Vec<u8>>> {
    let mut x509_certs: Vec<Vec<u8>> = Vec::new();
    // Read certificate file.
    let data = read(cert_file)?;

    // Trimming leading and tailing white spaces.
    let data = data.trim_ascii();

    // Parse all certs in the chain.
    let mut current: &[u8] = data;
    while current.len() > 0 {
        // pem.Decode: first PEM block of any type, plus the rest
        let Some((pem_bytes, rest)) = pem_decode(current) else {
                return Err(err_tls_unexpected_data(None).msgf(format!("Could not read PEM block from file {}", cert_file)).into());
            };
        current = rest;

        if let Err(error) = x509_parser::parse_x509_certificate(&pem_bytes) {
            return Err(err_tls_unexpected_data(None).msgf(format!("Failed to parse `{}`: {}", cert_file, error)).into());
        }

        x509_certs.push(pem_bytes);
    }

    if x509_certs.len() == 0 {
        return Err(err_tls_unexpected_data(None).msgf(format!("Empty public certificate file {}", cert_file)).into());
    }

    Ok(x509_certs)
}

/// Rust helper approximating encoding/pem.Decode: returns (decoded block bytes, rest).
/// TODO(port): block type / headers are dropped.
fn pem_decode(data: &[u8]) -> Option<(Vec<u8>, &[u8])> {
    let text = std::str::from_utf8(data).ok()?;
    let begin = text.find("-----BEGIN ")?;
    let end_marker = "-----END ";
    let end_idx = text[begin..].find(end_marker)? + begin;
    let end_line = text[end_idx..].find("-----\n").map(|i| end_idx + i + 6)
        .or_else(|| text[end_idx + end_marker.len()..].find("-----").map(|i| end_idx + end_marker.len() + i + 5))?;
    let block = &text[begin..end_line];
    let mut b64 = String::new();
    for line in block.lines().skip(1) { // the BEGIN line is the first
        if line.starts_with("-----END ") {
            break;
        }
        if line.contains(':') {
            continue; // header
        }
        b64.push_str(line.trim());
    }
    use base64::Engine as _;
    let der = base64::engine::general_purpose::STANDARD.decode(b64.as_bytes()).ok()?;
    Some((der, &data[end_line.min(data.len())..]))
}

/// LoadX509KeyPair - load an X509 key pair (private key , certificate)
/// from the provided paths. The private key may be encrypted and is
/// decrypted using the ENV_VAR: S3LITE_CERT_PASSWD.
pub fn load_x509_key_pair(cert_file: &str, key_file: &str) -> Result<TlsCertificate> {
    load_x509_key_pair_from(cert_file, key_file, &|path| std::fs::read(path), &env::get_value)
}

fn load_x509_key_pair_from(
    cert_file: &str,
    key_file: &str,
    read: &dyn Fn(&str) -> std::io::Result<Vec<u8>>,
    env_value: &dyn Fn(&str, &str) -> String,
) -> Result<TlsCertificate> {
    let cert_pem_block = read(cert_file)
        .map_err(|error| err_tls_read_error(None).msgf(format!("Unable to read the public key: {}", error)))?;
    let key_pem_block = read(key_file)
        .map_err(|error| err_tls_read_error(None).msgf(format!("Unable to read the private key: {}", error)))?;
    let key_str = String::from_utf8_lossy(&key_pem_block).to_string();
    check_private_key_text(&key_str)?;
    // x509.IsEncryptedPEMBlock(key): legacy "DEK-Info" header
    let key_pem_block = if key_str.contains("DEK-Info:") { decrypt_key_pem(&key_pem_block, env_value)? } else { key_pem_block };
    parse_x509_key_pair(&cert_pem_block, &key_pem_block)
}

/// Checks that the private key text holds a PEM end marker and nothing after its line.
fn check_private_key_text(key_str: &str) -> Result<()> {
    let (key_present, rest) = match key_str.rfind("-----END ") {
        Some(i) => {
            let after = &key_str[i..];
            let rest_start = after.find('\n').map(|n| i + n + 1).unwrap_or(key_str.len());
            (true, key_str[rest_start..].trim().to_string())
        }
        None => (false, String::new()),
    };
    if rest.len() > 0 {
        return Err(err_tls_unexpected_data(None).msgf("The private key contains additional data".to_string()).into());
    }
    if !key_present {
        return Err(err_tls_unexpected_data(None).msgf("The private key is not readable".to_string()).into());
    }
    Ok(())
}

/// Decrypts a legacy encrypted private key PEM with the password of the environment, back into PEM.
fn decrypt_key_pem(key_pem_block: &[u8], env_value: &dyn Fn(&str, &str) -> String) -> Result<Vec<u8>> {
    let password = env_value(ENV_CERT_PASSWORD, "");
    if password.len() == 0 {
        return Err(err_tls_no_password(None).into());
    }
    // key, _ := pem.Decode(keyPEMBlock); x509.DecryptPEMBlock(key, password)
    let Ok(block) = pem::parse(key_pem_block) else {
        return Err(err_tls_unexpected_data(None).msgf("The private key is not readable".to_string()).into());
    };
    let decrypted_key = match decrypt_legacy_pem(&block, password.as_bytes()) {
        Ok(k) => k,
        Err(dec_err) => return Err(err_tls_wrong_password(Some(&dec_err)).into()),
    };
    // keyPEMBlock = pem.EncodeToMemory(&pem.Block{Type: key.Type, Bytes: decryptedKey})
    Ok(pem::encode(&pem::Pem::new(block.tag(), decrypted_key)).into_bytes())
}

/// tls.X509KeyPair: parses the certificate chain and the private key.
fn parse_x509_key_pair(cert_pem_block: &[u8], key_pem_block: &[u8]) -> Result<TlsCertificate> {
    let certs: std::result::Result<Vec<_>, _> = CertificateDer::pem_slice_iter(cert_pem_block).collect();
    let certs = match certs {
        Ok(certificate) => certificate,
        Err(err) => return Err(err_tls_unexpected_data(None).msg(&err.to_string()).into()),
    };
    let key = match PrivateKeyDer::from_pem_slice(key_pem_block) {
        Ok(k) => k,
        Err(rustls::pki_types::pem::Error::NoItemsFound) => {
            return Err(err_tls_unexpected_data(None).msg("tls: failed to find any PEM data in key input").into());
        }
        Err(err) => return Err(err_tls_unexpected_data(None).msg(&err.to_string()).into()),
    };
    if certs.is_empty() {
        return Err(err_tls_unexpected_data(None).msg("tls: failed to find any PEM data in certificate input").into());
    }
    Ok(TlsCertificate { certificate: certs, private_key: Some(key) })
}

/// DecryptLegacyPEM - x509.DecryptPEMBlock: decrypts a PEM block encrypted according to RFC 1423 ("Proc-Type:
/// 4,ENCRYPTED" / "DEK-Info: <cipher>,<hex iv>") and returns the DER bytes.  Supported ciphers are DES-CBC,
/// DES-EDE3-CBC and AES-128/192/256-CBC; the key is derived with OpenSSL EVP_BytesToKey (MD5, one round).
/// Legacy PEM encryption has no integrity protection: a wrong password is detected through the padding only.
pub fn decrypt_legacy_pem(block: &pem::Pem, password: &[u8]) -> Result<Vec<u8>> {
    let dek = block.headers().get("DEK-Info").ok_or_else(|| anyhow!("x509: no DEK-Info header in block"))?;
    let (mode, hex_iv) = dek.split_once(',').ok_or_else(|| anyhow!("x509: malformed DEK-Info header"))?;
    let (key_size, block_size) = legacy_cipher_sizes(mode)?;
    let iv = hex::decode(hex_iv.trim()).map_err(|_| anyhow!("x509: malformed IV: {}", hex_iv))?;
    let key = evp_bytes_to_key(password, &iv, key_size);
    let mut buffer = block.contents().to_vec();
    cbc_decrypt_in_place(mode, &key, &iv, &mut buffer)?;
    // PKCS#7-like padding: N bytes of value N, N at most one block (the buffer is a whole number of blocks, so it
    // holds at least N bytes unless it is empty, which has no padding byte and counts as a wrong password)
    let padding = buffer.last().map_or(0, |byte| usize::from(*byte));
    if padding == 0 || padding > block_size || buffer[buffer.len() - padding..].iter().any(|byte| usize::from(*byte) != padding) {
        return Err(anyhow!("x509: decryption password incorrect"));
    }
    buffer.truncate(buffer.len() - padding);
    Ok(buffer)
}

/// The (key size, block size) of a legacy PEM cipher.
fn legacy_cipher_sizes(mode: &str) -> Result<(usize, usize)> {
    Ok(match mode {
        "DES-CBC" => (8, 8),
        "DES-EDE3-CBC" => (24, 8),
        "AES-128-CBC" => (16, 16),
        "AES-192-CBC" => (24, 16),
        "AES-256-CBC" => (32, 16),
        _ => return Err(anyhow!("x509: unknown encryption mode")),
    })
}

/// EVP_BytesToKey(MD5, salt = iv[..8], count = 1)
fn evp_bytes_to_key(password: &[u8], iv: &[u8], key_size: usize) -> Vec<u8> {
    use md5::Digest;
    let mut key: Vec<u8> = Vec::new();
    let mut digest: Vec<u8> = Vec::new();
    while key.len() < key_size {
        let mut hasher = md5::Md5::new();
        hasher.update(&digest);
        hasher.update(password);
        hasher.update(&iv[..iv.len().min(8)]);
        digest = hasher.finalize().to_vec();
        key.extend_from_slice(&digest);
    }
    key.truncate(key_size);
    key
}

fn incorrect_iv_size<E>(_: E) -> anyhow::Error {
    anyhow!("x509: incorrect IV size")
}

fn ragged_pem_data<E>(_: E) -> anyhow::Error {
    anyhow!("x509: encrypted PEM data is not a multiple of the block size")
}

/// Decrypts `buf` in place with the CBC cipher the legacy PEM mode names (the padding is checked by the caller).
fn cbc_decrypt_in_place(mode: &str, key: &[u8], iv: &[u8], buffer: &mut [u8]) -> Result<()> {
    use cbc::cipher::block_padding::NoPadding;
    use cbc::cipher::{BlockModeDecrypt, KeyIvInit};
    macro_rules! dec {
        ($c:ty) => {
            cbc::Decryptor::<$c>::new_from_slices(key, iv)
                .map_err(incorrect_iv_size)?
                .decrypt_padded::<NoPadding>(buffer)
                .map(|_| ())
                .map_err(ragged_pem_data)?
        };
    }
    match mode {
        "DES-CBC" => dec!(des::Des),
        "DES-EDE3-CBC" => dec!(des::TdesEde3),
        "AES-128-CBC" => dec!(aes::Aes128),
        "AES-192-CBC" => dec!(aes::Aes192),
        _ => dec!(aes::Aes256),
    }
    Ok(())
}

/// EnsureCertAndKey checks if both client certificate and key paths are provided
pub fn ensure_cert_and_key(client_cert: &str, client_key: &str) -> Result<()> {
    if (client_cert != "" && client_key == "") || (client_cert == "" && client_key != "") {
        return Err(anyhow!("cert and key must be specified as a pair"));
    }
    Ok(())
}

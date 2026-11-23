//! Implementation of the KES client wire protocol (kms-go/kes): mTLS HTTP client,
//! API key certificate generation (self-signed Ed25519) and the JSON request / response helpers.
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use anyhow::{anyhow, Result};
use base64::Engine as _;
use parking_lot::Mutex;
use serde::Deserialize;
use std::time::Duration;

use crate::kms_go::part_01_api_error::kes::{Client, ConnError};
use base64::Engine as _;
use crate::internal::crypto::Type as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use super::ApiError;
use crate::internal::kms::tls::Certificate;

// ---------------------------------------------------------------------------------------------
// API key

/// Decodes `kes:v1:<base64>` into the 32 byte Ed25519 seed.
pub(super) fn api_key_seed(raw: &str) -> Result<[u8; 32]> {
    let b64 = raw.strip_prefix("kes:v1:").ok_or_else(|| anyhow!("kes: invalid API key"))?;
    let decoded = base64::engine::general_purpose::STANDARD.decode(b64.trim()).map_err(|_| anyhow!("kes: invalid API key"))?;
    // 1 byte algorithm id (0 = Ed25519) + 64 byte Ed25519 private key (seed || public), or the bare 64 bytes.
    let key = match decoded.len() {
        65 => &decoded[1..],
        64 => &decoded[..],
        _ => return Err(anyhow!("kes: invalid API key")),
    };
    let mut seed = [0u8; 32];
    seed.copy_from_slice(&key[..32]);
    Ok(seed)
}


// ---------------------------------------------------------------------------------------------
// DER helpers

fn der(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    let n = content.len();
    if n < 0x80 {
        out.push(n as u8);
    } else if n <= 0xff {
        out.extend_from_slice(&[0x81, n as u8]);
    } else {
        out.extend_from_slice(&[0x82, (n >> 8) as u8, n as u8]);
    }
    out.extend_from_slice(content);
    out
}

const OID_ED25519: &[u8] = &[0x06, 0x03, 0x2b, 0x65, 0x70];

fn spki(pub_key: &[u8; 32]) -> Vec<u8> {
    let mut bits = vec![0u8];
    bits.extend_from_slice(pub_key);
    let mut certificate = der(0x30, OID_ED25519);
    certificate.extend(der(0x03, &bits));
    der(0x30, &certificate)
}

fn utc_time(timestamp: Timestamp) -> Vec<u8> {
    der(0x17, timestamp.format("%y%m%d%H%M%SZ").to_string().as_bytes())
}

fn name(cn: &str) -> Vec<u8> {
    let mut atv = vec![0x06, 0x03, 0x55, 0x04, 0x03];
    atv.extend(der(0x0c, cn.as_bytes()));
    der(0x30, &der(0x31, &der(0x30, &atv)))
}

// randomSerial returns a random positive certificate serial number.
fn random_serial() -> [u8; 8] {
    use rand::Rng;
    let mut serial = [0u8; 8];
    rand::rng().fill_bytes(&mut serial);
    serial[0] &= 0x7f;
    serial[0] |= 0x40;
    serial
}

// certificateExtensions encodes keyUsage (critical, digitalSignature) and extKeyUsage (clientAuth).
fn certificate_extensions() -> Vec<u8> {
    let mut ku = vec![0x06, 0x03, 0x55, 0x1d, 0x0f, 0x01, 0x01, 0xff];
    ku.extend(der(0x04, &der(0x03, &[0x07, 0x80])));
    let mut eku = vec![0x06, 0x03, 0x55, 0x1d, 0x25];
    eku.extend(der(0x04, &der(0x30, &[0x06, 0x08, 0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x02])));
    let mut exts = der(0x30, &ku);
    exts.extend(der(0x30, &eku));
    der(0xa3, &der(0x30, &exts))
}

// certificateTbs encodes the to-be-signed part of the self-signed client certificate.
fn certificate_tbs(pub_key: &[u8; 32], serial: &[u8; 8]) -> Vec<u8> {
    let now = Timestamp::now();
    let mut tbs = der(0xa0, &der(0x02, &[2]));
    tbs.extend(der(0x02, serial));
    tbs.extend(der(0x30, OID_ED25519));
    tbs.extend(name("s3.lite KES API key"));
    let mut validity = utc_time(now - std::time::Duration::from_secs(300));
    validity.extend(utc_time(now + chrono::Duration::days(365 * 10)));
    tbs.extend(der(0x30, &validity));
    tbs.extend(name("s3.lite KES API key"));
    tbs.extend(spki(pub_key));
    tbs.extend(certificate_extensions());
    der(0x30, &tbs)
}

/// GenerateCertificate returns a self-signed X.509 client certificate for the API key.
pub(super) fn generate_certificate(seed: &[u8; 32]) -> Certificate {
    use ed25519_dalek::Signer;
    let sk = ed25519_dalek::SigningKey::from_bytes(seed);
    let pub_key = *sk.verifying_key().as_bytes();
    let tbs = certificate_tbs(&pub_key, &random_serial());

    let signal = sk.sign(&tbs);
    let mut sig_bits = vec![0u8];
    sig_bits.extend_from_slice(&signal.to_bytes());
    let mut cert = tbs;
    cert.extend(der(0x30, OID_ED25519));
    cert.extend(der(0x03, &sig_bits));
    let cert = der(0x30, &cert);

    // PKCS#8 PrivateKeyInfo
    let mut pkcs8 = vec![0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20];
    pkcs8.extend_from_slice(seed);
    Certificate { certificate: vec![cert], private_key: pkcs8 }
}

// ---------------------------------------------------------------------------------------------
// HTTP client

/// The source of the client certificate: called for every request, so a certificate reloaded from disk is used
/// by the next request.
pub(crate) type CertificateSource = Box<dyn Fn() -> Certificate + Send + Sync>;

/// KesHttp is the HTTP stack behind a `kes::Client`: the root CAs of the server and the client certificate.
pub(crate) struct KesHttp {
    roots: Vec<Vec<u8>>,
    certificate: CertificateSource,
    cache: Mutex<Option<(Vec<u8>, reqwest::Client)>>,
}

impl KesHttp {
    pub(crate) fn new(roots: Vec<Vec<u8>>, certificate: CertificateSource) -> KesHttp {
        KesHttp { roots, certificate, cache: Mutex::new(None) }
    }

    fn builder(&self) -> reqwest::ClientBuilder {
        let builder = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .pool_max_idle_per_host(8);
        self.roots
            .iter()
            .filter_map(|der| reqwest::Certificate::from_der(der).ok())
            .fold(builder, |builder, root| builder.add_root_certificate(root))
    }

    /// Returns the reqwest client, rebuilding it when the client certificate rotated.
    pub(crate) fn client(&self) -> Result<reqwest::Client> {
        let certificate = (self.certificate)();
        let fingerprint = certificate.certificate.concat();
        if let Some((cached_fingerprint, client)) = &*self.cache.lock()
            && *cached_fingerprint == fingerprint
        {
            return Ok(client.clone());
        }
        let client = self.identity_client(&certificate)?;
        *self.cache.lock() = Some((fingerprint, client.clone()));
        Ok(client)
    }

    /// Builds a client that authenticates with the certificate chain and private key,
    /// trying the private key under each PEM label it may carry.
    fn identity_client(&self, certificate: &Certificate) -> Result<reqwest::Client> {
        let mut pem_chain = String::new();
        for der in certificate.certificate.iter() {
            pem_chain.push_str(&pem::encode(&pem::Pem::new("CERTIFICATE", der.clone())));
        }
        ["PRIVATE KEY", "RSA PRIVATE KEY", "EC PRIVATE KEY"]
            .into_iter()
            .find_map(|label| {
                let pem_text = format!("{}{}", pem_chain, pem::encode(&pem::Pem::new(label, certificate.private_key.clone())));
                let identity = reqwest::Identity::from_pem(pem_text.as_bytes()).ok();
                identity.and_then(|identity| self.builder().identity(identity).build().ok())
            })
            .ok_or_else(|| anyhow!("kes: unable to use the client certificate / private key"))
    }
}

fn api_error(status: u16, body: &[u8]) -> anyhow::Error {
    #[derive(Deserialize, Default)]
    struct Msg {
        #[serde(default)]
        message: String,
    }
    let mut msg = serde_json::from_slice::<Msg>(body).map(|body| body.message).unwrap_or_default();
    if msg.is_empty() {
        msg = String::from_utf8_lossy(body).trim().to_string();
    }
    if msg.is_empty() {
        msg = reqwest::StatusCode::from_u16(status).ok().and_then(|status| status.canonical_reason()).unwrap_or("").to_string();
    }
    anyhow::Error::new(ApiError { status: status as i32, message: std::borrow::Cow::Owned(msg) })
}

impl Client {
    /// Sends a request to the first endpoint that answers; HTTP error statuses are returned as
    /// `kes::Error`, connection failures as `kes::ConnError`.
    pub(super) async fn perform_round_trip(&self, method: reqwest::Method, path: &str, body: Option<serde_json::Value>) -> Result<Vec<u8>> {
        if self.endpoints.is_empty() {
            return Err(anyhow!("kes: no endpoint provided"));
        }
        let http = self.http.client()?;
        let mut last_error = anyhow!("kes: no endpoint reachable");
        let start = if self.endpoints.len() > 1 { rand::random_range(0..self.endpoints.len()) } else { 0 };
        for offset in 0..self.endpoints.len() {
            let endpoint = &self.endpoints[(start + offset) % self.endpoints.len()];
            let url = format!("{}{}", endpoint.trim_end_matches('/'), path);
            let mut request = http.request(method.clone(), &url);
            if let Some(payload) = &body {
                request = request.header("Content-Type", "application/json").body(payload.to_string());
            }
            match send_request(request, endpoint).await {
                Attempt::Answered(result) => return result,
                Attempt::Unreachable(error) => last_error = error,
            }
        }
        Err(last_error)
    }
}

/// The outcome of sending a request to one endpoint.
enum Attempt {
    /// The endpoint answered; carries the response body or the API error.
    Answered(Result<Vec<u8>>),
    /// The endpoint could not be reached.
    Unreachable(anyhow::Error),
}

async fn send_request(request: reqwest::RequestBuilder, endpoint: &str) -> Attempt {
    match request.send().await {
        Ok(response) => Attempt::Answered(read_response(response).await),
        Err(error) => Attempt::Unreachable(anyhow::Error::new(ConnError { host: endpoint.to_string(), err: format!("{:#}", anyhow::Error::new(error)) })),
    }
}

async fn read_response(response: reqwest::Response) -> Result<Vec<u8>> {
    let status = response.status().as_u16();
    let bytes = response.bytes().await.map_err(anyhow::Error::new)?;
    if status >= 300 {
        return Err(api_error(status, &bytes));
    }
    Ok(bytes.to_vec())
}

pub(super) fn esc(name: &str) -> String {
    percent_encoding::utf8_percent_encode(name, percent_encoding::NON_ALPHANUMERIC).to_string()
}

pub(super) fn b64(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

pub(super) fn unb64(text: &str) -> Result<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(text).map_err(|error| anyhow!("kes: invalid response encoding: {}", error))
}

#[cfg(test)]
mod tests;

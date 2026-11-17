//! Implementation of the KES client wire protocol (kms-go/kes): mTLS HTTP client,
//! API key certificate generation (self-signed Ed25519) and the JSON request / response helpers.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use anyhow::{anyhow, Result};
use base64::Engine as _;
use parking_lot::Mutex;
use serde::Deserialize;
use std::sync::Arc;
use std::time::Duration;
use sha2::{Digest, Sha256};

use super::kes::*;
use super::ApiError;

// ---------------------------------------------------------------------------------------------
// API key

/// Decodes `kes:v1:<base64>` into the 32 byte Ed25519 seed.
pub(super) fn apiKeySeed(raw: &str) -> Result<[u8; 32]> {
    let b64 = raw.strip_prefix("kes:v1:").ok_or_else(|| anyhow!("kes: invalid API key"))?;
    let b = base64::engine::general_purpose::STANDARD.decode(b64.trim()).map_err(|_| anyhow!("kes: invalid API key"))?;
    // 1 byte algorithm id (0 = Ed25519) + 64 byte Ed25519 private key (seed || public), or the bare 64 bytes.
    let key = match b.len() {
        65 => &b[1..],
        64 => &b[..],
        _ => return Err(anyhow!("kes: invalid API key")),
    };
    let mut seed = [0u8; 32];
    seed.copy_from_slice(&key[..32]);
    Ok(seed)
}

fn signingKey(raw: &str) -> Result<ed25519_dalek::SigningKey> {
    Ok(ed25519_dalek::SigningKey::from_bytes(&apiKeySeed(raw)?))
}

/// Hex SHA-256 of the DER encoded public key (PKIX): the identity of the API key.
pub(super) fn apiKeyIdentity(raw: &str) -> String {
    match signingKey(raw) {
        Ok(k) => hex::encode(Sha256::digest(spki(k.verifying_key().as_bytes()))),
        Err(_) => String::new(),
    }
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

fn spki(pubKey: &[u8; 32]) -> Vec<u8> {
    let mut bits = vec![0u8];
    bits.extend_from_slice(pubKey);
    let mut c = der(0x30, OID_ED25519);
    c.extend(der(0x03, &bits));
    der(0x30, &c)
}

fn utcTime(t: Timestamp) -> Vec<u8> {
    der(0x17, t.format("%y%m%d%H%M%SZ").to_string().as_bytes())
}

fn name(cn: &str) -> Vec<u8> {
    let mut atv = vec![0x06, 0x03, 0x55, 0x04, 0x03];
    atv.extend(der(0x0c, cn.as_bytes()));
    der(0x30, &der(0x31, &der(0x30, &atv)))
}

// randomSerial returns a random positive certificate serial number.
fn randomSerial() -> [u8; 8] {
    use rand::Rng;
    let mut serial = [0u8; 8];
    rand::rng().fill_bytes(&mut serial);
    serial[0] &= 0x7f;
    serial[0] |= 0x40;
    serial
}

// certificateExtensions encodes keyUsage (critical, digitalSignature) and extKeyUsage (clientAuth).
fn certificateExtensions() -> Vec<u8> {
    let mut ku = vec![0x06, 0x03, 0x55, 0x1d, 0x0f, 0x01, 0x01, 0xff];
    ku.extend(der(0x04, &der(0x03, &[0x07, 0x80])));
    let mut eku = vec![0x06, 0x03, 0x55, 0x1d, 0x25];
    eku.extend(der(0x04, &der(0x30, &[0x06, 0x08, 0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x02])));
    let mut exts = der(0x30, &ku);
    exts.extend(der(0x30, &eku));
    der(0xa3, &der(0x30, &exts))
}

// certificateTbs encodes the to-be-signed part of the self-signed client certificate.
fn certificateTbs(pubKey: &[u8; 32], serial: &[u8; 8]) -> Vec<u8> {
    let now = Timestamp::now();
    let mut tbs = der(0xa0, &der(0x02, &[2]));
    tbs.extend(der(0x02, serial));
    tbs.extend(der(0x30, OID_ED25519));
    tbs.extend(name("s3.lite KES API key"));
    let mut validity = utcTime(now - chrono::Duration::minutes(5));
    validity.extend(utcTime(now + chrono::Duration::days(365 * 10)));
    tbs.extend(der(0x30, &validity));
    tbs.extend(name("s3.lite KES API key"));
    tbs.extend(spki(pubKey));
    tbs.extend(certificateExtensions());
    der(0x30, &tbs)
}

/// GenerateCertificate returns a self-signed X.509 client certificate for the API key.
pub(super) fn generateCertificate(raw: &str) -> Result<(Vec<Vec<u8>>, Vec<u8>)> {
    use ed25519_dalek::Signer;
    let sk = signingKey(raw)?;
    let pubKey = *sk.verifying_key().as_bytes();
    let tbs = certificateTbs(&pubKey, &randomSerial());

    let sig = sk.sign(&tbs);
    let mut sigBits = vec![0u8];
    sigBits.extend_from_slice(&sig.to_bytes());
    let mut cert = tbs;
    cert.extend(der(0x30, OID_ED25519));
    cert.extend(der(0x03, &sigBits));
    let cert = der(0x30, &cert);

    // PKCS#8 PrivateKeyInfo
    let mut pkcs8 = vec![0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20];
    pkcs8.extend_from_slice(&apiKeySeed(raw)?);
    Ok((vec![cert], pkcs8))
}

// ---------------------------------------------------------------------------------------------
// HTTP client

/// A client certificate: DER chain + private key DER (PKCS#8 / PKCS#1 / SEC1).
pub type CertParts = (Vec<Vec<u8>>, Vec<u8>);

/// Implemented by the TLS certificate types a caller hands to the KES client.
pub trait KesCertificate: Sized {
    fn from_parts(chain: Vec<Vec<u8>>, key: Vec<u8>) -> Self;
}

impl KesCertificate for crate::internal::kms::tls::Certificate {
    fn from_parts(chain: Vec<Vec<u8>>, key: Vec<u8>) -> Self {
        crate::internal::kms::tls::Certificate { Certificate: chain, PrivateKey: key }
    }
}

/// Implemented by the TLS config types a caller hands to `NewClientWithConfig`.
pub trait KesTlsConfig {
    fn into_http(self) -> KesHttp;
}

impl KesTlsConfig for crate::internal::kms::tls::Config {
    fn into_http(self) -> KesHttp {
        let getCert = self.GetClientCertificate;
        KesHttp {
            roots: self.RootCAs.map(|p| p.0).unwrap_or_default(),
            insecure: false,
            getCert: Some(Arc::new(move || {
                getCert.as_ref().and_then(|f| {
                    f(&crate::internal::kms::tls::CertificateRequestInfo)
                        .ok()
                        .map(|c| (c.Certificate, c.PrivateKey))
                })
            })),
            cache: Mutex::new(None),
        }
    }
}

/// KesHttp is the HTTP stack behind a `kes::Client` (stored in `Client::HTTPClient`).
pub struct KesHttp {
    roots: Vec<Vec<u8>>,
    insecure: bool,
    getCert: Option<Arc<dyn Fn() -> Option<CertParts> + Send + Sync>>,
    cache: Mutex<Option<(Vec<u8>, reqwest::Client)>>,
}

impl KesHttp {
    /// An HTTP stack without client certificate and with the system roots.
    pub fn plain() -> KesHttp {
        KesHttp { roots: Vec::new(), insecure: false, getCert: None, cache: Mutex::new(None) }
    }

    /// An HTTP stack presenting the given client certificate.
    pub fn with_cert(chain: Vec<Vec<u8>>, key: Vec<u8>) -> KesHttp {
        KesHttp { roots: Vec::new(), insecure: false, getCert: Some(Arc::new(move || Some((chain.clone(), key.clone())))), cache: Mutex::new(None) }
    }

    fn builder(&self) -> reqwest::ClientBuilder {
        let mut b = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).connect_timeout(Duration::from_secs(10)).timeout(Duration::from_secs(30)).pool_max_idle_per_host(8);
        for der in self.roots.iter() {
            if let Ok(c) = reqwest::Certificate::from_der(der) {
                b = b.add_root_certificate(c);
            }
        }
        if self.insecure {
            b = b.danger_accept_invalid_certs(true);
        }
        b
    }

    /// Returns the reqwest client, rebuilding it when the client certificate rotated.
    pub fn client(&self) -> Result<reqwest::Client> {
        let cert = self.getCert.as_ref().and_then(|f| f());
        let fp: Vec<u8> = cert.as_ref().map(|c| c.0.concat()).unwrap_or_default();
        if let Some((cfp, c)) = &*self.cache.lock()
            && *cfp == fp {
                return Ok(c.clone());
            }
        let cl = match &cert {
            Some((chain, key)) => self.identityClient(chain, key)?,
            None => self.builder().build()?,
        };
        *self.cache.lock() = Some((fp, cl.clone()));
        Ok(cl)
    }

    /// Builds a client that authenticates with the certificate chain and private key,
    /// trying the private key under each PEM label it may carry.
    fn identityClient(&self, chain: &[Vec<u8>], key: &[u8]) -> Result<reqwest::Client> {
        let mut pemChain = String::new();
        for d in chain.iter() {
            pemChain.push_str(&pem::encode(&pem::Pem::new("CERTIFICATE", d.clone())));
        }
        for label in ["PRIVATE KEY", "RSA PRIVATE KEY", "EC PRIVATE KEY"] {
            let pemText = format!("{}{}", pemChain, pem::encode(&pem::Pem::new(label, key.to_vec())));
            if let Ok(id) = reqwest::Identity::from_pem(pemText.as_bytes())
                && let Ok(cl) = self.builder().identity(id).build()
            {
                return Ok(cl);
            }
        }
        Err(anyhow!("kes: unable to use the client certificate / private key"))
    }
}

fn apiError(status: u16, body: &[u8]) -> anyhow::Error {
    #[derive(Deserialize, Default)]
    struct Msg {
        #[serde(default)]
        message: String,
    }
    let mut msg = serde_json::from_slice::<Msg>(body).map(|m| m.message).unwrap_or_default();
    if msg.is_empty() {
        msg = String::from_utf8_lossy(body).trim().to_string();
    }
    if msg.is_empty() {
        msg = reqwest::StatusCode::from_u16(status).ok().and_then(|s| s.canonical_reason()).unwrap_or("").to_string();
    }
    anyhow::Error::new(ApiError { status: status as i32, message: std::borrow::Cow::Owned(msg) })
}

impl Client {
    fn http(&self) -> Result<Arc<KesHttp>> {
        if let Some(h) = &self.HTTPClient
            && let Ok(k) = h.clone().downcast::<KesHttp>() {
                return Ok(k);
            }
        Ok(Arc::new(KesHttp::plain()))
    }

    /// Sends a request to the first endpoint that answers; HTTP error statuses are returned as
    /// `kes::Error`, connection failures as `kes::ConnError`.
    pub(super) async fn roundTrip(&self, method: &str, path: &str, body: Option<serde_json::Value>) -> Result<Vec<u8>> {
        if self.Endpoints.is_empty() {
            return Err(anyhow!("kes: no endpoint provided"));
        }
        let http = self.http()?.client()?;
        let mut last: Option<anyhow::Error> = None;
        let start = if self.Endpoints.len() > 1 { rand::random_range(0..self.Endpoints.len()) } else { 0 };
        for i in 0..self.Endpoints.len() {
            let ep = &self.Endpoints[(start + i) % self.Endpoints.len()];
            let url = format!("{}{}", ep.trim_end_matches('/'), path);
            let mut rb = http.request(reqwest::Method::from_bytes(method.as_bytes())?, &url);
            if let Some(b) = &body {
                rb = rb.header("Content-Type", "application/json").body(serde_json::to_vec(b)?);
            }
            match sendRequest(rb, ep).await {
                Attempt::Answered(result) => return result,
                Attempt::Unreachable(err) => last = Some(err),
            }
        }
        Err(last.unwrap_or_else(|| anyhow!("kes: no endpoint reachable")))
    }
}

/// The outcome of sending a request to one endpoint.
enum Attempt {
    /// The endpoint answered; carries the response body or the API error.
    Answered(Result<Vec<u8>>),
    /// The endpoint could not be reached.
    Unreachable(anyhow::Error),
}

async fn sendRequest(rb: reqwest::RequestBuilder, ep: &str) -> Attempt {
    match rb.send().await {
        Ok(resp) => Attempt::Answered(readResponse(resp).await),
        Err(e) => Attempt::Unreachable(anyhow::Error::new(ConnError { Host: ep.to_string(), Err: format!("{:#}", anyhow::Error::new(e)) })),
    }
}

async fn readResponse(resp: reqwest::Response) -> Result<Vec<u8>> {
    let status = resp.status().as_u16();
    let bytes = resp.bytes().await.map_err(anyhow::Error::new)?;
    if status >= 300 {
        return Err(apiError(status, &bytes));
    }
    Ok(bytes.to_vec())
}

pub(super) fn esc(name: &str) -> String {
    percent_encoding::utf8_percent_encode(name, percent_encoding::NON_ALPHANUMERIC).to_string()
}

pub(super) fn b64(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

pub(super) fn unb64(s: &str) -> Result<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(s).map_err(|e| anyhow!("kes: invalid response encoding: {}", e))
}

//! The peer side of a TLS connection: what an accepted connection carries, what a certificate says, and the chain
//! check of a client certificate.
use anyhow::{anyhow, bail, Result};
use rustls::crypto::aws_lc_rs;
use rustls::pki_types::{CertificateDer, UnixTime};
use rustls::server::WebPkiClientVerifier;
use s3lite_time::Timestamp;
use std::sync::Arc;
use x509_parser::prelude::*;

/// The state of an established TLS connection (what a request handler may ask: version, suite, ALPN, peer chain).
#[derive(Clone, Debug, Default)]
pub struct TlsConnInfo {
    /// Wire value of the protocol version (0x0303 = TLS 1.2, 0x0304 = TLS 1.3).
    pub version: u16,
    pub handshake_complete: bool,
    pub cipher_suite: u16,
    pub negotiated_protocol: String,
    pub server_name: String,
    /// The certificates the peer sent, leaf first.
    pub peer_certificates: Vec<CertificateDer<'static>>,
}

/// The fields of a certificate the server looks at.
#[derive(Clone, Debug, Default)]
pub struct CertSummary {
    pub is_ca: bool,
    /// The extended key usage extension is present and allows client authentication (or any usage).
    pub client_auth_usage: bool,
    pub subject_cn: String,
    pub subject_orgs: Vec<String>,
    pub issuer_cn: String,
    pub issuer_raw: Vec<u8>,
    pub subject_raw: Vec<u8>,
    pub not_before: Timestamp,
    pub not_after: Timestamp,
    pub dns_names: Vec<String>,
    pub email_addresses: Vec<String>,
    pub uris: Vec<String>,
    /// Dotted OIDs.
    pub public_key_algorithm: String,
    pub signature_algorithm: String,
}

fn values<'a, 'b: 'a>(it: impl Iterator<Item = &'a AttributeTypeAndValue<'b>>) -> Vec<String> {
    it.filter_map(|attribute| attribute.as_str().ok().map(str::to_string)).collect()
}

fn first_cn(name: &X509Name<'_>) -> String {
    values(name.iter_common_name()).into_iter().next().unwrap_or_default()
}

fn time_of(asn1_time: &ASN1Time) -> Timestamp {
    Timestamp::from_unix(asn1_time.timestamp(), 0).unwrap_or_default()
}

fn alt_names(certificate: &X509Certificate<'_>) -> (Vec<String>, Vec<String>, Vec<String>) {
    let (mut dns, mut mail, mut uris) = (Vec::new(), Vec::new(), Vec::new());
    if let Ok(Some(san)) = certificate.subject_alternative_name() {
        for gn in &san.value.general_names {
            match gn {
                GeneralName::DNSName(name) => dns.push(name.to_string()),
                GeneralName::RFC822Name(name) => mail.push(name.to_string()),
                GeneralName::URI(name) => uris.push(name.to_string()),
                _ => {}
            }
        }
    }
    (dns, mail, uris)
}

/// Parses a DER certificate (nothing may follow it) into its [`CertSummary`].
pub fn summarize(der: &[u8]) -> Result<CertSummary> {
    let (rest, certificate) = parse_x509_certificate(der).map_err(|error| anyhow!("x509: malformed certificate: {error}"))?;
    if !rest.is_empty() {
        bail!("x509: trailing data");
    }
    let (dns_names, email_addresses, uris) = alt_names(&certificate);
    let client_auth_usage = matches!(certificate.extended_key_usage(), Ok(Some(eku)) if eku.value.any || eku.value.client_auth);
    Ok(CertSummary {
        is_ca: certificate.is_ca(),
        client_auth_usage,
        subject_cn: first_cn(certificate.subject()),
        subject_orgs: values(certificate.subject().iter_organization()),
        issuer_cn: first_cn(certificate.issuer()),
        issuer_raw: certificate.issuer().as_raw().to_vec(),
        subject_raw: certificate.subject().as_raw().to_vec(),
        not_before: time_of(&certificate.validity().not_before),
        not_after: time_of(&certificate.validity().not_after),
        dns_names,
        email_addresses,
        uris,
        public_key_algorithm: certificate.public_key().algorithm.algorithm.to_id_string(),
        signature_algorithm: certificate.signature_algorithm.algorithm.to_id_string(),
    })
}

/// Checks that `end_entity` is a valid client certificate (client authentication usage, validity period, signatures)
/// chaining through `intermediates` to one of the DER `roots` (webpki, as the handshake would).
pub fn verify_client_chain(roots: &[Vec<u8>], end_entity: &[u8], intermediates: &[Vec<u8>]) -> Result<()> {
    let store = crate::cert::root_store_from_der(roots);
    let provider = Arc::new(aws_lc_rs::default_provider());
    let verifier = WebPkiClientVerifier::builder_with_provider(Arc::new(store), provider)
        .build()
        .map_err(|error| anyhow!("x509: {error}"))?;
    let end = CertificateDer::from(end_entity);
    let inter: Vec<CertificateDer<'_>> = intermediates.iter().map(|der| CertificateDer::from(der.as_slice())).collect();
    verifier
        .verify_client_cert(&end, &inter, UnixTime::now())
        .map(|_| ())
        .map_err(|error| anyhow!("x509: {error}"))
}

#[cfg(test)]
#[path = "peer_tests.rs"]
mod peer_tests;

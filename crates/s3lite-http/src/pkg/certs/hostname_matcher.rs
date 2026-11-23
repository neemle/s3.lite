use rustls::pki_types::pem::PemObject as _;
use parking_lot::RwLock as PLRwLock;
use rustls::pki_types::CertificateDer;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use s3lite_tlskit::{ClientHelloInfo, GetCertificateFunc, GetClientCertificateFunc, TlsCertificate};
use s3lite_ctx::Ctx;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio_util::sync::CancellationToken;
use s3lite_tlskit::config::{};

/// The host a certificate is checked against: a DNS name (wildcards match one label) or an IP address.
pub(super) struct HostnameMatcher {
    pub(super) host: String,
    pub(super) ip: Option<std::net::IpAddr>,
}

impl HostnameMatcher {
pub(super) fn new(host: &str) -> HostnameMatcher {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        let ip = host.trim_start_matches('[').trim_end_matches(']').parse().ok();
        HostnameMatcher { host, ip }
    }

fn dns_matches(&self, pattern: &str) -> bool {
        let pattern = pattern.trim_end_matches('.').to_ascii_lowercase();
        match pattern.strip_prefix("*.") {
            // wildcard only matches a single label
            Some(rest) => self.host.split_once('.').is_some_and(|(label, tail)| !label.is_empty() && tail == rest),
            None => pattern == self.host,
        }
    }

fn name_matches(&self, name: &x509_parser::extensions::GeneralName<'_>) -> bool {
        use x509_parser::extensions::GeneralName;
        match name {
            GeneralName::DNSName(dns_name) => self.ip.is_none() && self.dns_matches(dns_name),
            GeneralName::IPAddress(octets) => self.ip.is_some_and(|ip| match ip {
                std::net::IpAddr::V4(ipv4_address) => *octets == ipv4_address.octets().as_slice(),
                std::net::IpAddr::V6(ipv6_address) => *octets == ipv6_address.octets().as_slice(),
            }),
            _ => false,
        }
    }

pub(super) fn accepts(&self, certificate: &x509_parser::certificate::X509Certificate<'_>) -> bool {
        match certificate.subject_alternative_name() {
            Ok(Some(alternative_names)) => alternative_names.value.general_names.iter().any(|name| self.name_matches(name)),
            // legacy: fall back to the common name
            _ => self.ip.is_none() && certificate.subject().iter_common_name().any(|common_name| common_name.as_str().is_ok_and(|text| self.dns_matches(text))),
        }
    }
}

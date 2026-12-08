use super::HostnameMatcher;
use rustls::pki_types::{pem::PemObject as _, CertificateDer};

macro_rules! cert {
    ($name:literal) => {
        CertificateDer::pem_slice_iter(include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/", $name))).next().unwrap().unwrap().to_vec()
    };
}

fn accepts(der: &[u8], host: &str) -> bool {
    let (_, certificate) = x509_parser::parse_x509_certificate(der).unwrap();
    HostnameMatcher::new(host).accepts(&certificate)
}

#[test]
fn a_wildcard_matches_exactly_one_label() {
    let wildcard = cert!("x509/wildcard.crt");
    assert!(accepts(&wildcard, "a.example.com") && accepts(&wildcard, "A.Example.COM."));
    assert!(!accepts(&wildcard, "example.com") && !accepts(&wildcard, "a.b.example.com") && !accepts(&wildcard, ".example.com"));
    assert!(!accepts(&wildcard, "a.example.org") && !accepts(&wildcard, "10.0.0.1"));
}

#[test]
fn an_ip_address_is_matched_by_its_octets_and_never_by_a_dns_name() {
    let valid = cert!("reference_tls/valid.crt");
    assert!(accepts(&valid, "127.0.0.1") && accepts(&valid, "node2") && accepts(&valid, "localhost"));
    assert!(!accepts(&valid, "127.0.0.2") && !accepts(&valid, "other"));
    let both = cert!("x509/ip6.crt");
    assert!(accepts(&both, "::1") && accepts(&both, "[::1]") && accepts(&both, "10.1.2.3"));
    assert!(!accepts(&both, "::2") && !accepts(&both, "10.1.2.4") && !accepts(&both, "ip6"));
}

#[test]
fn without_alternative_names_the_common_name_counts_for_names_only() {
    let legacy = cert!("x509/legacy_cn.crt");
    assert!(accepts(&legacy, "legacy.example"));
    assert!(!accepts(&legacy, "other.example") && !accepts(&legacy, "127.0.0.1"));
}

#[test]
fn a_name_of_another_kind_matches_nothing() {
    let email = cert!("x509/email_only.crt");
    assert!(!accepts(&email, "ops@example.com") && !accepts(&email, "example.com") && !accepts(&email, "10.0.0.1"));
}

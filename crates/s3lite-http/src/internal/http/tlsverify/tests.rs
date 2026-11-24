use super::{hostname_text, ip_text, rfc3339, validity_text, x509_text, GoVerifier};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{pem::PemObject as _, CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, DigitallySignedStruct, Error as TlsError, SignatureScheme};
use std::sync::Arc;

macro_rules! cert {
    ($name:literal) => {
        CertificateDer::pem_slice_iter(include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/", $name))).next().unwrap().unwrap().to_vec()
    };
}

#[test]
fn validity_texts_name_the_time_and_the_bound_and_survive_a_broken_certificate() {
    let valid = cert!("go_tls/valid.crt");
    assert!(validity_text(&valid, 0).contains("is before"));
    assert!(validity_text(&valid, 4_000_000_000_000).contains("is after"));
    assert_eq!(validity_text(b"junk", 0), "x509: certificate has expired or is not yet valid");
    assert_eq!(rfc3339(i64::MAX), i64::MAX.to_string());
    assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
}

#[test]
fn every_kind_of_rejection_has_a_crypto_x509_text() {
    let valid = cert!("go_tls/valid.crt");
    assert!(x509_text(&CertificateError::NotValidYet, &valid, "node2", 0).contains("is before"));
    assert!(x509_text(&CertificateError::Expired, &valid, "node2", 4_000_000_000_000).contains("is after"));
    assert!(x509_text(&CertificateError::NotValidForName, &valid, "other.example", 0).starts_with("x509: certificate is valid for"));
    assert_eq!(x509_text(&CertificateError::InvalidPurpose, &valid, "node2", 0), "x509: certificate specifies an incompatible key usage");
    assert_eq!(x509_text(&CertificateError::BadEncoding, &valid, "node2", 0), "x509: BadEncoding");
    assert_eq!(x509_text(&CertificateError::UnknownIssuer, &valid, "node2", 0), "x509: certificate signed by unknown authority");
    assert_eq!(x509_text(&CertificateError::BadSignature, &valid, "node2", 0), "x509: certificate signed by unknown authority");
}

#[test]
fn a_host_the_certificate_is_not_valid_for_is_explained_by_what_it_has() {
    let valid = cert!("go_tls/valid.crt");
    assert_eq!(hostname_text(&valid, "10.9.9.9"), "x509: certificate is valid for 127.0.0.1, not 10.9.9.9");
    assert!(hostname_text(&valid, "other.example").starts_with("x509: certificate is valid for localhost, node1"));
    let names = cert!("go_tls/san.crt");
    assert_eq!(hostname_text(&names, "127.0.0.1"), "x509: cannot validate certificate for 127.0.0.1 because it doesn't contain any IP SANs");
    assert_eq!(hostname_text(&names, "[::1]"), "x509: cannot validate certificate for [::1] because it doesn't contain any IP SANs");
    let both = cert!("x509/ip6.crt");
    assert_eq!(hostname_text(&both, "10.9.9.9"), "x509: certificate is valid for ::1, 10.1.2.3, not 10.9.9.9");
    let email = cert!("x509/email_only.crt");
    assert_eq!(hostname_text(&email, "name.example"), "x509: certificate is not valid for any names, but wanted to match name.example");
    let legacy = cert!("x509/legacy_cn.crt");
    assert_eq!(hostname_text(&legacy, "legacy.example"), "x509: certificate relies on legacy Common Name field, use SANs instead");
    assert_eq!(hostname_text(&legacy, "other.example"), "x509: certificate is not valid for any names, but wanted to match other.example");
    assert_eq!(hostname_text(b"junk", "h"), "x509: certificate is not valid for any names, but wanted to match h");
}

#[test]
fn only_addresses_of_four_or_sixteen_bytes_are_ip_names() {
    use x509_parser::extensions::GeneralName;
    assert_eq!(ip_text(&GeneralName::IPAddress(&[10, 0, 0, 1])).unwrap(), "10.0.0.1");
    assert_eq!(ip_text(&GeneralName::IPAddress(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1])).unwrap(), "::1");
    assert!(ip_text(&GeneralName::IPAddress(&[1, 2, 3])).is_none());
    assert!(ip_text(&GeneralName::DNSName("x")).is_none());
}

/// A verifier that refuses everything with the error it was given.
#[derive(Debug)]
struct Refusing(TlsError);

impl ServerCertVerifier for Refusing {
    fn verify_server_cert(&self, _: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, TlsError> {
        Err(self.0.clone())
    }
    fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, TlsError> {
        Err(self.0.clone())
    }
    fn verify_tls13_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, TlsError> {
        Err(self.0.clone())
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        Vec::new()
    }
}

#[test]
fn a_certificate_error_is_renamed_by_the_go_verifier_and_any_other_error_passes_through() {
    let leaf = CertificateDer::from(cert!("go_tls/valid.crt"));
    let name = ServerName::try_from("node2").unwrap();
    let other = GoVerifier { inner: Arc::new(Refusing(TlsError::General("refused".to_string()))) };
    let error = other.verify_server_cert(&leaf, &[], &name, &[], UnixTime::now()).unwrap_err();
    assert_eq!(error, TlsError::General("refused".to_string()));
    assert!(other.supported_verify_schemes().is_empty());
    let unknown = GoVerifier { inner: Arc::new(Refusing(TlsError::InvalidCertificate(CertificateError::UnknownIssuer))) };
    let text = unknown.verify_server_cert(&leaf, &[], &name, &[], UnixTime::now()).unwrap_err().to_string();
    assert!(text.contains("x509: certificate signed by unknown authority"), "{text}");
}

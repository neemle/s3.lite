use super::*;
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
    let valid = cert!("reference_tls/valid.crt");
    assert!(validity_text(&valid, 0).contains("is before"));
    assert!(validity_text(&valid, 4_000_000_000_000).contains("is after"));
    assert_eq!(validity_text(b"junk", 0), "x509: certificate has expired or is not yet valid");
    assert_eq!(rfc3339(i64::MAX), i64::MAX.to_string());
    assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
}

#[test]
fn every_kind_of_rejection_has_a_crypto_x509_text() {
    let valid = cert!("reference_tls/valid.crt");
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
    let valid = cert!("reference_tls/valid.crt");
    assert_eq!(hostname_text(&valid, "10.9.9.9"), "x509: certificate is valid for 127.0.0.1, not 10.9.9.9");
    assert!(hostname_text(&valid, "other.example").starts_with("x509: certificate is valid for localhost, node1"));
    let names = cert!("reference_tls/san.crt");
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
fn a_certificate_error_is_renamed_by_the_reference_verifier_and_any_other_error_passes_through() {
    let leaf = CertificateDer::from(cert!("reference_tls/valid.crt"));
    let name = ServerName::try_from("node2").unwrap();
    let other = WireVerifier { inner: Arc::new(Refusing(TlsError::General("refused".to_string()))) };
    let error = other.verify_server_cert(&leaf, &[], &name, &[], UnixTime::now()).unwrap_err();
    assert_eq!(error, TlsError::General("refused".to_string()));
    assert!(other.supported_verify_schemes().is_empty());
    let unknown = WireVerifier { inner: Arc::new(Refusing(TlsError::InvalidCertificate(CertificateError::UnknownIssuer))) };
    let text = unknown.verify_server_cert(&leaf, &[], &name, &[], UnixTime::now()).unwrap_err().to_string();
    assert!(text.contains("x509: certificate signed by unknown authority"), "{text}");
}

const ALERT_TEXT: &[(AlertDescription, &str)] = &[
    (AlertDescription::CloseNotify, "close notify"),
    (AlertDescription::UnexpectedMessage, "unexpected message"),
    (AlertDescription::BadRecordMac, "bad record MAC"),
    (AlertDescription::HandshakeFailure, "handshake failure"),
    (AlertDescription::BadCertificate, "bad certificate"),
    (AlertDescription::UnsupportedCertificate, "unsupported certificate"),
    (AlertDescription::CertificateRevoked, "revoked certificate"),
    (AlertDescription::CertificateExpired, "expired certificate"),
    (AlertDescription::CertificateUnknown, "unknown certificate"),
    (AlertDescription::IllegalParameter, "illegal parameter"),
    (AlertDescription::UnknownCA, "unknown certificate authority"),
    (AlertDescription::AccessDenied, "access denied"),
    (AlertDescription::DecodeError, "error decoding message"),
    (AlertDescription::DecryptError, "error decrypting message"),
    (AlertDescription::ProtocolVersion, "protocol version not supported"),
    (AlertDescription::InternalError, "internal error"),
    (AlertDescription::NoApplicationProtocol, "no application protocol"),
    (AlertDescription::CertificateRequired, "certificate required"),
    (AlertDescription::Unknown(200), "alert(200)"),
];

#[test]
fn tls_alerts_are_reported_with_the_remote_reason() {
    for &(alert, expected) in ALERT_TEXT {
        let failure = std::io::Error::new(std::io::ErrorKind::InvalidData, TlsError::AlertReceived(alert));
        assert_eq!(wire_tls_connect_error(failure).to_string(), format!("remote error: tls: {expected}"));
    }
}

#[test]
fn client_tls_errors_keep_certificate_types_and_classify_plain_http() {
    let refusal = CertificateVerificationError("x509: certificate signed by unknown authority".into());
    let tls = TlsError::InvalidCertificate(CertificateError::Other(OtherError(Arc::new(refusal))));
    let converted = wire_tls_connect_error(std::io::Error::other(tls));
    assert!(converted.downcast_ref::<CertificateVerificationError>().is_some());
    assert_eq!(wire_err_type(&converted), "*tls.CertificateVerificationError");
    assert_eq!(
        converted.to_string(),
        "tls: failed to verify certificate: x509: certificate signed by unknown authority"
    );
    let plain = TlsError::InvalidMessage(InvalidMessage::InvalidContentType);
    let converted = wire_tls_connect_error(std::io::Error::other(plain));
    assert_eq!(wire_err_type(&converted), "tls.RecordHeaderError");
    assert_eq!(converted.to_string(), "tls: first record does not look like a TLS handshake");

    let external = TlsError::InvalidCertificate(CertificateError::Other(OtherError(Arc::new(std::io::Error::other(
        "key rejected",
    )))));
    let converted = wire_tls_connect_error(std::io::Error::other(external));
    assert!(converted.downcast_ref::<std::io::Error>().is_some());
    assert!(converted.to_string().contains("key rejected"));
    let reset = wire_tls_connect_error(std::io::Error::from(std::io::ErrorKind::ConnectionReset));
    assert_eq!(reset.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::ConnectionReset);
}

#[test]
fn transport_diagnostics_identify_dial_and_upgrade_errors() {
    let address = "node3.example:443";
    for (kind, detail) in [
        (std::io::ErrorKind::ConnectionRefused, "connect: connection refused"),
        (std::io::ErrorKind::TimedOut, "i/o timeout"),
    ] {
        let error = wire_dial_error(address, std::io::Error::from(kind).into());
        assert_eq!(error.to_string(), format!("dial tcp {address}: {detail}"));
        assert_eq!(wire_err_type(&error), "*net.OpError");
        assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), kind);
    }
    let error = wire_dial_error(address, std::io::Error::other("too many sockets").into());
    assert_eq!(error.to_string(), "too many sockets");
    let error = wire_dial_error(address, anyhow!("host unknown"));
    assert_eq!(error.to_string(), "host unknown");
    assert_eq!(wire_err_type(&error), std::any::type_name::<anyhow::Error>());
    assert_eq!(wire_err_type(&anyhow!("handshake error: closed")), "*ws.ConnectionRejectedError");
    assert_eq!(wire_err_type(&anyhow!("unexpected HTTP response status 426")), "ws.StatusError");
}

#[tokio::test]
async fn a_plain_http_request_on_the_tls_port_gets_an_explanatory_bad_request() {
    let (server, mut client) = tokio::io::duplex(512);
    client.write_all(b"GET /archive HTTP/1.1\r\n\r\n").await.unwrap();
    let error = accept_tls(Box::new(server)).await.err().unwrap();
    assert_eq!(wire_err_type(&error), "tls.RecordHeaderError");
    let mut reply = String::new();
    client.read_to_string(&mut reply).await.unwrap();
    assert_eq!(reply, "HTTP/1.0 400 Bad Request\r\n\r\nClient sent an HTTP request to an HTTPS server.\n");

    let (server, mut client) = tokio::io::duplex(16);
    client.write_all(b"GE").await.unwrap();
    client.shutdown().await.unwrap();
    let error = accept_tls(Box::new(server)).await.err().unwrap();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::UnexpectedEof);
}

#[tokio::test]
async fn rewound_tls_stream_replays_the_header_and_keeps_bidirectional_io() {
    let (server, mut client) = tokio::io::duplex(32);
    let mut rewound = RewindConn { pre: b"head".to_vec(), pos: 0, inner: Box::new(server) };
    client.write_all(b"tail").await.unwrap();
    assert_eq!(rewound.read_u8().await.unwrap(), b'h');
    let mut rest = [0; 7];
    rewound.read_exact(&mut rest).await.unwrap();
    assert_eq!(&rest, b"eadtail");

    rewound.write_all(b"reply").await.unwrap();
    rewound.flush().await.unwrap();
    rewound.shutdown().await.unwrap();
    let mut reply = Vec::new();
    client.read_to_end(&mut reply).await.unwrap();
    assert_eq!(reply, b"reply");
}

#[tokio::test]
async fn a_non_tls_record_is_rejected_by_the_client_hello_parser() {
    let (server, mut client) = tokio::io::duplex(24);
    client.write_all(b"not a TLS record").await.unwrap();
    client.shutdown().await.unwrap();
    let error = accept_tls(Box::new(server)).await.err().unwrap();
    let io = error.downcast_ref::<std::io::Error>().unwrap();
    assert_eq!(io.kind(), std::io::ErrorKind::InvalidData);
}

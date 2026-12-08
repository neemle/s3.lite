//! The text and the type the reference gives a failed dial or handshake, for every alert and error class the
//! grid logs.
use rustls::{AlertDescription, CertificateError, Error as TlsError, InvalidMessage};
use s3lite_http::internal::http::{accept_tls, wire_dial_error, wire_err_type, wire_tls_connect_error, CertificateVerificationError};
use std::io::ErrorKind;
use std::sync::Arc;
use tokio::io::AsyncWriteExt;

fn tls_failure(error: TlsError) -> std::io::Error {
    std::io::Error::new(ErrorKind::InvalidData, error)
}

#[test]
fn every_alert_reads_like_the_reference_alert() {
    let known = [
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
    ];
    for (alert, text) in known {
        let error = wire_tls_connect_error(tls_failure(TlsError::AlertReceived(alert)));
        assert_eq!(error.to_string(), format!("remote error: tls: {text}"));
    }
    let other = wire_tls_connect_error(tls_failure(TlsError::AlertReceived(AlertDescription::UserCanceled)));
    assert_eq!(other.to_string(), "remote error: tls: alert(90)");
}

#[test]
fn handshake_failures_keep_their_cause_or_become_the_reference_text() {
    let garbage = wire_tls_connect_error(tls_failure(TlsError::InvalidMessage(InvalidMessage::InvalidContentType)));
    assert_eq!(garbage.to_string(), "tls: first record does not look like a TLS handshake");
    assert_eq!(wire_err_type(&garbage), "tls.RecordHeaderError");

    let verified = wire_tls_connect_error(tls_failure(TlsError::InvalidCertificate(CertificateError::Other(rustls::OtherError(Arc::new(CertificateVerificationError(
        "x509: certificate signed by unknown authority".to_string(),
    )))))));
    assert_eq!(verified.to_string(), "tls: failed to verify certificate: x509: certificate signed by unknown authority");
    assert_eq!(wire_err_type(&verified), "*tls.CertificateVerificationError");

    let foreign = wire_tls_connect_error(tls_failure(TlsError::InvalidCertificate(CertificateError::Other(rustls::OtherError(Arc::new(std::fmt::Error))))));
    assert!(wire_err_type(&foreign).contains("anyhow"), "{}", wire_err_type(&foreign));
    let plain_io = wire_tls_connect_error(std::io::Error::new(ErrorKind::BrokenPipe, "pipe"));
    assert_eq!(plain_io.to_string(), "pipe");
    let other_tls = wire_tls_connect_error(tls_failure(TlsError::HandshakeNotComplete));
    assert!(other_tls.downcast_ref::<std::io::Error>().is_some());
}

#[test]
fn the_type_of_an_error_follows_its_text() {
    assert_eq!(wire_err_type(&anyhow::anyhow!("handshake error: refused")), "*ws.ConnectionRejectedError");
    assert_eq!(wire_err_type(&anyhow::anyhow!("unexpected HTTP response status: 500")), "ws.StatusError");
    assert_eq!(wire_err_type(&anyhow::anyhow!("dial tcp 10.0.0.1:9000: i/o timeout")), "*net.OpError");
    assert_eq!(wire_err_type(&anyhow::anyhow!("anything else")), std::any::type_name::<anyhow::Error>());
}

#[test]
fn a_dial_error_reads_like_the_reference_dial_error() {
    let refused = wire_dial_error("10.0.0.1:9000", anyhow::Error::new(std::io::Error::new(ErrorKind::ConnectionRefused, "refused")));
    assert_eq!(refused.to_string(), "dial tcp 10.0.0.1:9000: connect: connection refused");
    let timed_out = wire_dial_error("10.0.0.1:9000", anyhow::Error::new(std::io::Error::new(ErrorKind::TimedOut, "slow")));
    assert_eq!(timed_out.to_string(), "dial tcp 10.0.0.1:9000: i/o timeout");
    let other = wire_dial_error("10.0.0.1:9000", anyhow::Error::new(std::io::Error::new(ErrorKind::PermissionDenied, "denied")));
    assert_eq!(other.to_string(), "denied");
    let not_io = wire_dial_error("10.0.0.1:9000", anyhow::anyhow!("not an io error"));
    assert_eq!(not_io.to_string(), "not an io error");
}

#[tokio::test]
async fn a_connection_that_ends_before_a_record_header_is_an_error() {
    let (client, server) = tokio::io::duplex(1024);
    drop(client);
    assert!(accept_tls(Box::new(server)).await.is_err());
    let (mut client, server) = tokio::io::duplex(1024);
    client.write_all(b"\x16\x03\x01").await.unwrap();
    drop(client);
    assert!(accept_tls(Box::new(server)).await.is_err(), "a header cut short");
}

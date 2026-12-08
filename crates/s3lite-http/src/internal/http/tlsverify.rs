//! Rust-only: the reference style TLS error texts and the reference behaviour for plain HTTP on a TLS port.
//!
//! rustls reports a rejected certificate as `invalid peer certificate: UnknownIssuer`, the reference (crypto/tls +
//! crypto/x509) as `tls: failed to verify certificate: x509: certificate signed by unknown authority`. Operators grep
//! the logs for the reference text and a mixed reference/Rust cluster has to show the same errors, so `goVerifier`
//! wraps the webpki verifier and renames what it rejects, and `goTlsConnectError` turns the handshake io::Error of a
//! client into the reference error.
#![warn(unused_must_use)]
use super::Conn;
use anyhow::{anyhow, bail, Result};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{AlertDescription, CertificateError, DigitallySignedStruct, Error as TlsError, InvalidMessage, OtherError, SignatureScheme};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};

// CertificateVerificationError - the reference's *tls.CertificateVerificationError.
#[derive(Debug, Clone)]
pub struct CertificateVerificationError(pub String);

impl std::fmt::Display for CertificateVerificationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "tls: failed to verify certificate: {}", self.0)
    }
}

impl std::error::Error for CertificateVerificationError {}

// goVerifier - the webpki server verifier; a rejected certificate carries the text of the reference's
// crypto/x509.
#[derive(Debug)]
pub(crate) struct WireVerifier {
    pub inner: Arc<dyn ServerCertVerifier>,
}

impl ServerCertVerifier for WireVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, TlsError> {
        let verified = self.inner.verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now);
        verified.map_err(|error| match error {
            TlsError::InvalidCertificate(ce) => {
                let text = x509_text(&ce, end_entity.as_ref(), &server_name.to_str(), now.as_secs());
                TlsError::InvalidCertificate(CertificateError::Other(OtherError(Arc::new(CertificateVerificationError(text)))))
            }
            other => other,
        })
    }
    fn verify_tls12_signature(&self, message: &[u8], certificate: &CertificateDer<'_>, signature: &DigitallySignedStruct) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        self.inner.verify_tls12_signature(message, certificate, signature)
    }
    fn verify_tls13_signature(&self, message: &[u8], certificate: &CertificateDer<'_>, signature: &DigitallySignedStruct) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        self.inner.verify_tls13_signature(message, certificate, signature)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

// x509Text - the crypto/x509 error text for a certificate webpki rejected.
fn x509_text(ce: &CertificateError, leaf: &[u8], host: &str, now: u64) -> String {
    match ce {
        CertificateError::Expired | CertificateError::ExpiredContext { .. } => validity_text(leaf, now),
        CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. } => validity_text(leaf, now),
        CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => hostname_text(leaf, host),
        CertificateError::InvalidPurpose | CertificateError::InvalidPurposeContext { .. } => {
            "x509: certificate specifies an incompatible key usage".to_string()
        }
        CertificateError::UnknownIssuer | CertificateError::BadSignature => "x509: certificate signed by unknown authority".to_string(),
        other => format!("x509: {:?}", other),
    }
}

fn rfc3339(secs: i64) -> String {
    match chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0) {
        Some(time) => time.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        None => secs.to_string(),
    }
}

// validityText - x509.CertificateInvalidError{Reason: Expired}: "current time X is after|before Y".
fn validity_text(der: &[u8], now: u64) -> String {
    let head = "x509: certificate has expired or is not yet valid";
    let (_, cert) = match x509_parser::parse_x509_certificate(der) {
        Ok(certificate) => certificate,
        Err(_) => return head.to_string(),
    };
    let (nb, na, now) = (cert.validity().not_before.timestamp(), cert.validity().not_after.timestamp(), now as i64);
    if now < nb {
        format!("{}: current time {} is before {}", head, rfc3339(now), rfc3339(nb))
    } else {
        format!("{}: current time {} is after {}", head, rfc3339(now), rfc3339(na))
    }
}

// hostnameText - x509.HostnameError.Error().
fn hostname_text(der: &[u8], host: &str) -> String {
    use x509_parser::extensions::GeneralName;
    let (_, cert) = match x509_parser::parse_x509_certificate(der) {
        Ok(certificate) => certificate,
        Err(_) => return format!("x509: certificate is not valid for any names, but wanted to match {}", host),
    };
    let names: Vec<GeneralName> = cert.subject_alternative_name().ok().flatten().map(|extension| extension.value.general_names.clone()).unwrap_or_default();
    let is_ip = host.trim_matches(|character| character == '[' || character == ']').parse::<std::net::IpAddr>().is_ok();
    if cert.subject_alternative_name().ok().flatten().is_none() && cert.subject().iter_common_name().any(|common_name| common_name.as_str().map(|name| name == host).unwrap_or(false)) {
        return "x509: certificate relies on legacy Common Name field, use SANs instead".to_string();
    }
    let ips: Vec<String> = names.iter().filter_map(|n| ip_text(n)).collect();
    let dns: Vec<String> = names.iter().filter_map(|n| if let GeneralName::DNSName(dns_name) = n { Some(dns_name.to_string()) } else { None }).collect();
    if is_ip && ips.is_empty() {
        return format!("x509: cannot validate certificate for {} because it doesn't contain any IP SANs", host);
    }
    let valid = if is_ip { ips.join(", ") } else { dns.join(", ") };
    if valid.is_empty() {
        return format!("x509: certificate is not valid for any names, but wanted to match {}", host);
    }
    format!("x509: certificate is valid for {}, not {}", valid, host)
}

fn ip_text(n: &x509_parser::extensions::GeneralName) -> Option<String> {
    match n {
        x509_parser::extensions::GeneralName::IPAddress(octets) => match octets.len() {
            4 => Some(std::net::Ipv4Addr::new(octets[0], octets[1], octets[2], octets[3]).to_string()),
            16 => <[u8; 16]>::try_from(*octets).ok().map(|address| std::net::Ipv6Addr::from(address).to_string()),
            _ => None,
        },
        _ => None,
    }
}

// goAlert - crypto/tls alert.String() of a TLS alert the peer sent.
fn wire_alert(alert: &AlertDescription) -> String {
    let alert_text = match alert {
        AlertDescription::CloseNotify => "close notify",
        AlertDescription::UnexpectedMessage => "unexpected message",
        AlertDescription::BadRecordMac => "bad record MAC",
        AlertDescription::HandshakeFailure => "handshake failure",
        AlertDescription::BadCertificate => "bad certificate",
        AlertDescription::UnsupportedCertificate => "unsupported certificate",
        AlertDescription::CertificateRevoked => "revoked certificate",
        AlertDescription::CertificateExpired => "expired certificate",
        AlertDescription::CertificateUnknown => "unknown certificate",
        AlertDescription::IllegalParameter => "illegal parameter",
        AlertDescription::UnknownCA => "unknown certificate authority",
        AlertDescription::AccessDenied => "access denied",
        AlertDescription::DecodeError => "error decoding message",
        AlertDescription::DecryptError => "error decrypting message",
        AlertDescription::ProtocolVersion => "protocol version not supported",
        AlertDescription::InternalError => "internal error",
        AlertDescription::NoApplicationProtocol => "no application protocol",
        AlertDescription::CertificateRequired => "certificate required",
        other => return format!("remote error: tls: alert({})", u8::from(*other)),
    };
    format!("remote error: tls: {}", alert_text)
}

// goErrType - the reference %T of an error that is logged with its type, e.g.
// "(*tls.CertificateVerificationError)".
pub fn wire_err_type(error: &anyhow::Error) -> String {
    if error.downcast_ref::<CertificateVerificationError>().is_some() {
        return "*tls.CertificateVerificationError".to_string();
    }
    let message = error.to_string();
    if message.starts_with("handshake error: ") {
        return "*ws.ConnectionRejectedError".to_string();
    }
    if message.starts_with("unexpected HTTP response status") {
        return "ws.StatusError".to_string();
    }
    if message.starts_with("dial tcp ") {
        return "*net.OpError".to_string();
    }
    if message.starts_with("tls: first record") {
        return "tls.RecordHeaderError".to_string();
    }
    std::any::type_name::<anyhow::Error>().to_string()
}

// goDialError - net.OpError text of a failed dial ("dial tcp host:port: connect: connection refused").
pub fn wire_dial_error(address: &str, error: anyhow::Error) -> anyhow::Error {
    let kind = match error.downcast_ref::<std::io::Error>().map(std::io::Error::kind) {
        Some(k) => k,
        None => return error,
    };
    let why = match kind {
        std::io::ErrorKind::ConnectionRefused => "connect: connection refused",
        std::io::ErrorKind::TimedOut => "i/o timeout",
        _ => return error,
    };
    anyhow::Error::new(std::io::Error::new(kind, format!("dial tcp {}: {}", address, why)))
}

// goTlsConnectError - the error of a failed client handshake, as the reference's crypto/tls words
// it.
pub fn wire_tls_connect_error(error: std::io::Error) -> anyhow::Error {
    let tls = error.get_ref().and_then(|i| i.downcast_ref::<TlsError>());
    match tls {
        Some(TlsError::InvalidCertificate(CertificateError::Other(other))) => {
            if let Some(verification_error) = other.0.downcast_ref::<CertificateVerificationError>() {
                return anyhow::Error::new(verification_error.clone());
            }
        }
        Some(TlsError::InvalidMessage(InvalidMessage::InvalidContentType)) => {
            return anyhow!("tls: first record does not look like a TLS handshake");
        }
        Some(TlsError::AlertReceived(alert)) => return anyhow!("{}", wire_alert(alert)),
        _ => {}
    }
    anyhow::Error::new(error)
}

// ---- plain HTTP on a TLS port ----

// tlsRecordHeaderLooksLikeHTTP - net/http: the first 5 bytes of a plain HTTP request.
fn tls_record_header_looks_like_http(header: &[u8; 5]) -> bool {
    matches!(header, b"GET /" | b"HEAD " | b"POST " | b"PUT /" | b"OPTIO")
}

// rewindConn - the 5 bytes already read from a connection, then the connection itself.
pub struct RewindConn {
    pre: Vec<u8>,
    pos: usize,
    inner: Conn,
}

impl AsyncRead for RewindConn {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        if self.pos < self.pre.len() {
            let n = std::cmp::min(buffer.remaining(), self.pre.len() - self.pos);
            let from = self.pos;
            buffer.put_slice(&self.pre[from..from + n]);
            self.pos += n;
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut self.inner).poll_read(cx, buffer)
    }
}

impl AsyncWrite for RewindConn {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &[u8]) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buffer)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

// acceptTls - reads the ClientHello of a TLS connection. Like net/http, a plain HTTP request on a TLS port is answered
// with `400 Client sent an HTTP request to an HTTPS server.` before the connection is closed.
pub async fn accept_tls(mut connection: Conn) -> Result<tokio_rustls::StartHandshake<RewindConn>> {
    let mut hdr = [0u8; 5];
    connection.read_exact(&mut hdr).await?;
    if tls_record_header_looks_like_http(&hdr) {
        let _ = connection.write_all(b"HTTP/1.0 400 Bad Request\r\n\r\nClient sent an HTTP request to an HTTPS server.\n").await;
        let _ = connection.shutdown().await;
        bail!("tls: first record does not look like a TLS handshake");
    }
    let io = RewindConn { pre: hdr.to_vec(), pos: 0, inner: connection };
    Ok(tokio_rustls::LazyConfigAcceptor::new(rustls::server::Acceptor::default(), io).await?)
}

#[cfg(test)]
mod tests;

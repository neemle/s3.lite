//! Rust-only: Go style TLS error texts and the Go behaviour for plain HTTP on a TLS port.
//!
//! rustls reports a rejected certificate as `invalid peer certificate: UnknownIssuer`, Go (crypto/tls + crypto/x509) as
//! `tls: failed to verify certificate: x509: certificate signed by unknown authority`. Operators grep the logs for the
//! Go text and a mixed Go/Rust cluster has to show the same errors, so `goVerifier` wraps the webpki verifier and
//! renames what it rejects, and `goTlsConnectError` turns the handshake io::Error of a client into the Go error.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::Conn;
use anyhow::{anyhow, bail, Result};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{AlertDescription, CertificateError, DigitallySignedStruct, Error as TlsError, InvalidMessage, OtherError, SignatureScheme};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};

// CertificateVerificationError - Go's *tls.CertificateVerificationError.
#[derive(Debug, Clone)]
pub struct CertificateVerificationError(pub String);

impl std::fmt::Display for CertificateVerificationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "tls: failed to verify certificate: {}", self.0)
    }
}

impl std::error::Error for CertificateVerificationError {}

// goVerifier - the webpki server verifier; a rejected certificate carries the text of Go's crypto/x509.
#[derive(Debug)]
pub struct goVerifier {
    pub inner: Arc<dyn ServerCertVerifier>,
}

impl ServerCertVerifier for goVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, TlsError> {
        let r = self.inner.verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now);
        r.map_err(|e| match e {
            TlsError::InvalidCertificate(ce) => {
                let text = x509Text(&ce, end_entity.as_ref(), &server_name.to_str(), now.as_secs());
                TlsError::InvalidCertificate(CertificateError::Other(OtherError(Arc::new(CertificateVerificationError(text)))))
            }
            other => other,
        })
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        self.inner.verify_tls12_signature(m, c, d)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        self.inner.verify_tls13_signature(m, c, d)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

// x509Text - the crypto/x509 error text for a certificate webpki rejected.
fn x509Text(ce: &CertificateError, leaf: &[u8], host: &str, now: u64) -> String {
    match ce {
        CertificateError::Expired | CertificateError::ExpiredContext { .. } => validityText(leaf, now),
        CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. } => validityText(leaf, now),
        CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => hostnameText(leaf, host),
        CertificateError::InvalidPurpose | CertificateError::InvalidPurposeContext { .. } => {
            "x509: certificate specifies an incompatible key usage".to_string()
        }
        CertificateError::UnknownIssuer | CertificateError::BadSignature => "x509: certificate signed by unknown authority".to_string(),
        other => format!("x509: {:?}", other),
    }
}

fn rfc3339(secs: i64) -> String {
    match chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0) {
        Some(t) => t.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        None => secs.to_string(),
    }
}

// validityText - x509.CertificateInvalidError{Reason: Expired}: "current time X is after|before Y".
fn validityText(der: &[u8], now: u64) -> String {
    let head = "x509: certificate has expired or is not yet valid";
    let (_, cert) = match x509_parser::parse_x509_certificate(der) {
        Ok(c) => c,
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
fn hostnameText(der: &[u8], host: &str) -> String {
    use x509_parser::extensions::GeneralName;
    let (_, cert) = match x509_parser::parse_x509_certificate(der) {
        Ok(c) => c,
        Err(_) => return format!("x509: certificate is not valid for any names, but wanted to match {}", host),
    };
    let names: Vec<GeneralName> = cert.subject_alternative_name().ok().flatten().map(|s| s.value.general_names.clone()).unwrap_or_default();
    let isIp = host.trim_matches(|c| c == '[' || c == ']').parse::<std::net::IpAddr>().is_ok();
    if cert.subject_alternative_name().ok().flatten().is_none() && cert.subject().iter_common_name().any(|c| c.as_str().map(|s| s == host).unwrap_or(false)) {
        return "x509: certificate relies on legacy Common Name field, use SANs instead".to_string();
    }
    let ips: Vec<String> = names.iter().filter_map(|n| ipText(n)).collect();
    let dns: Vec<String> = names.iter().filter_map(|n| if let GeneralName::DNSName(d) = n { Some(d.to_string()) } else { None }).collect();
    if isIp && ips.is_empty() {
        return format!("x509: cannot validate certificate for {} because it doesn't contain any IP SANs", host);
    }
    let valid = if isIp { ips.join(", ") } else { dns.join(", ") };
    if valid.is_empty() {
        return format!("x509: certificate is not valid for any names, but wanted to match {}", host);
    }
    format!("x509: certificate is valid for {}, not {}", valid, host)
}

fn ipText(n: &x509_parser::extensions::GeneralName) -> Option<String> {
    match n {
        x509_parser::extensions::GeneralName::IPAddress(b) => match b.len() {
            4 => Some(std::net::Ipv4Addr::new(b[0], b[1], b[2], b[3]).to_string()),
            16 => Some(std::net::Ipv6Addr::from(<[u8; 16]>::try_from(*b).ok()?).to_string()),
            _ => None,
        },
        _ => None,
    }
}

// goAlert - crypto/tls alert.String() of a TLS alert the peer sent.
fn goAlert(a: &AlertDescription) -> String {
    let s = match a {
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
    format!("remote error: tls: {}", s)
}

// goErrType - the Go %T of an error that is logged with its type, e.g. "(*tls.CertificateVerificationError)".
pub fn goErrType(e: &anyhow::Error) -> String {
    if e.downcast_ref::<CertificateVerificationError>().is_some() {
        return "*tls.CertificateVerificationError".to_string();
    }
    let msg = e.to_string();
    if msg.starts_with("handshake error: ") {
        return "*ws.ConnectionRejectedError".to_string();
    }
    if msg.starts_with("unexpected HTTP response status") {
        return "ws.StatusError".to_string();
    }
    if msg.starts_with("dial tcp ") {
        return "*net.OpError".to_string();
    }
    if msg.starts_with("tls: first record") {
        return "tls.RecordHeaderError".to_string();
    }
    std::any::type_name::<anyhow::Error>().to_string()
}

// goDialError - net.OpError text of a failed dial ("dial tcp host:port: connect: connection refused").
pub fn goDialError(addr: &str, e: anyhow::Error) -> anyhow::Error {
    let kind = match e.downcast_ref::<std::io::Error>().map(|i| i.kind()) {
        Some(k) => k,
        None => return e,
    };
    let why = match kind {
        std::io::ErrorKind::ConnectionRefused => "connect: connection refused",
        std::io::ErrorKind::TimedOut => "i/o timeout",
        _ => return e,
    };
    anyhow::Error::new(std::io::Error::new(kind, format!("dial tcp {}: {}", addr, why)))
}

// goTlsConnectError - the error of a failed client handshake, as Go's crypto/tls words it.
pub fn goTlsConnectError(e: std::io::Error) -> anyhow::Error {
    let tls = e.get_ref().and_then(|i| i.downcast_ref::<TlsError>());
    match tls {
        Some(TlsError::InvalidCertificate(CertificateError::Other(o))) => {
            if let Some(c) = o.0.downcast_ref::<CertificateVerificationError>() {
                return anyhow::Error::new(c.clone());
            }
        }
        Some(TlsError::InvalidMessage(InvalidMessage::InvalidContentType)) => {
            return anyhow!("tls: first record does not look like a TLS handshake");
        }
        Some(TlsError::AlertReceived(a)) => return anyhow!("{}", goAlert(a)),
        _ => {}
    }
    anyhow::Error::new(e)
}

// ---- plain HTTP on a TLS port ----

// tlsRecordHeaderLooksLikeHTTP - net/http: the first 5 bytes of a plain HTTP request.
fn tlsRecordHeaderLooksLikeHTTP(h: &[u8; 5]) -> bool {
    matches!(h, b"GET /" | b"HEAD " | b"POST " | b"PUT /" | b"OPTIO")
}

// rewindConn - the 5 bytes already read from a connection, then the connection itself.
pub struct rewindConn {
    pre: Vec<u8>,
    pos: usize,
    inner: Conn,
}

impl AsyncRead for rewindConn {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        if self.pos < self.pre.len() {
            let n = std::cmp::min(buf.remaining(), self.pre.len() - self.pos);
            let from = self.pos;
            buf.put_slice(&self.pre[from..from + n]);
            self.pos += n;
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl AsyncWrite for rewindConn {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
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
pub async fn acceptTls(mut conn: Conn) -> Result<tokio_rustls::StartHandshake<rewindConn>> {
    let mut hdr = [0u8; 5];
    conn.read_exact(&mut hdr).await?;
    if tlsRecordHeaderLooksLikeHTTP(&hdr) {
        let _ = conn.write_all(b"HTTP/1.0 400 Bad Request\r\n\r\nClient sent an HTTP request to an HTTPS server.\n").await;
        let _ = conn.shutdown().await;
        bail!("tls: first record does not look like a TLS handshake");
    }
    let io = rewindConn { pre: hdr.to_vec(), pos: 0, inner: conn };
    Ok(tokio_rustls::LazyConfigAcceptor::new(rustls::server::Acceptor::default(), io).await?)
}

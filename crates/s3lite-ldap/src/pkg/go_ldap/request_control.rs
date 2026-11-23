use std::fmt;
use anyhow::{Result, anyhow};
use std::sync::Arc;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};

// A control of a request (oid, criticality, value) and of a response.
pub(super) type RequestControl = (String, bool, Option<Vec<u8>>);

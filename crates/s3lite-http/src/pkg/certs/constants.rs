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

/// The signal that makes a certificate manager reload (`Watch`, `ReloadOnSignal`).
pub const SIGHUP: i32 = 1;

/// set once a certs.Manager listens to SIGHUP (reloads the certificates): the signal must not end the process then.
pub(super) static SIGHUP_RELOADS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

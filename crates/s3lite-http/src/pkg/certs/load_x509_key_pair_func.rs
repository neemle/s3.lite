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

// -------------------------------------------------------------------------------------------
// Certificate
// -------------------------------------------------------------------------------------------

/// LoadX509KeyPairFunc - provides a type for custom cert loader functions.
pub(crate) type LoadX509KeyPairFunc<T> = Arc<dyn Fn(&str, &str) -> Result<T> + Send + Sync>;

use rustls_pki_types::pem::PemObject as _;
use rustls_pki_types::{CertificateDer, PrivateKeyDer};
use crate::internal::kms::conn::{MIN_KES, Type};
use crate::internal::kms::kes::KesConn;
use crate::internal::kms::kms::{DEFAULT_LATENCY_BUCKETS, KMS};
use crate::internal::kms::secret_key::parse_secret_key;
use anyhow::anyhow;
use crate::prelude::Result;
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use std::sync::atomic::AtomicU64;
use tokio_util::sync::CancellationToken;
use crate::kms_go::{CertificateSource, KesHttp, kes};
use crate::internal::pkg::{certs, ellipses, env};
use s3lite_kernel::pkg::envname;

// ConnectionOptions is a structure containing options for connecting
// to a KMS.
#[derive(Debug, Clone, Default)]
pub struct ConnectionOptions {
    pub ca_dir: String, // Path to directory (or file) containing CA certificates
}

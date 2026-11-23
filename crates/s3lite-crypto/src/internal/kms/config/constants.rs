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

// Environment variables of the s3.lite KMS (MinKMS). This build has no client for it: a configuration that sets one of them is
// refused (`is_present`).
pub(crate) const ENV_KMS_ENDPOINT: &str = "S3LITE_KMS_SERVER";

pub(crate) const ENV_KMS_ENCLAVE: &str = "S3LITE_KMS_ENCLAVE";

pub(crate) const ENV_KMS_DEFAULT_KEY: &str = "S3LITE_KMS_SSE_KEY";

pub(crate) const ENV_KMSAPI_KEY: &str = "S3LITE_KMS_API_KEY";

// Environment variables for s3.lite KES.
pub(crate) const ENV_KES_ENDPOINT: &str = "S3LITE_KMS_KES_ENDPOINT";

// One or multiple KES endpoints, separated by ','
pub(crate) const ENV_KES_DEFAULT_KEY: &str = "S3LITE_KMS_KES_KEY_NAME";

// The default key name used for IAM data and when no key ID is specified on a bucket
pub(crate) const ENV_KESAPI_KEY: &str = "S3LITE_KMS_KES_API_KEY";

// Access credential for KES - API keys and private key / certificate are mutually exclusive
pub(crate) const ENV_KES_CLIENT_KEY: &str = "S3LITE_KMS_KES_KEY_FILE";

// Path to TLS private key for authenticating to KES with mTLS - usually prefer API keys
pub(crate) const ENV_KES_CLIENT_CERT: &str = "S3LITE_KMS_KES_CERT_FILE";

// Path to TLS certificate for authenticating to KES with mTLS - usually prefer API keys
pub(crate) const ENV_KES_SERVER_CA: &str = "S3LITE_KMS_KES_CAPATH";

// Path to file/directory containing CA certificates to verify the KES server certificate
pub(crate) const ENV_KES_CLIENT_PASSWORD: &str = "S3LITE_KMS_KES_KEY_PASSWORD";

// Optional password to decrypt an encrypt TLS private key

// Environment variables for static KMS key.
pub const ENV_KMS_SECRET_KEY: &str = "S3LITE_KMS_SECRET_KEY";

// Static KMS key in the form "<key-name>:<base64-32byte-key>". Implements a subset of KMS/KES APIs
pub(crate) const ENV_KMS_SECRET_KEY_FILE: &str = "S3LITE_KMS_SECRET_KEY_FILE";

// Path to a file to read the static KMS key from

// EnvKMSReplicateKeyID is an env. variable that controls whether s3.lite
// replicates the KMS key ID. By default, KMS key ID replication is enabled
// but can be turned off.
pub const ENV_KMS_REPLICATE_KEY_ID: &str = "S3LITE_KMS_REPLICATE_KEYID";

// By default, replicating KMS key IDs is enabled.
pub(super) static REPLICATE_KEY_ID: LazyLock<bool> = LazyLock::new(|| {
    !s3lite_kernel::pkg::envname::var(ENV_KMS_REPLICATE_KEY_ID).is_some_and(|value| value.eq_ignore_ascii_case("off"))
});

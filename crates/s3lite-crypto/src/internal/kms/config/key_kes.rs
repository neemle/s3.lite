use rustls_pki_types::pem::PemObject as _;
use rustls_pki_types::{CertificateDer, PrivateKeyDer};
use crate::internal::kms::conn::{MIN_KES, Type};
use crate::internal::kms::kes::KesConn;
use crate::internal::kms::kms::{DEFAULT_LATENCY_BUCKETS, KMS};
use crate::internal::kms::secret_key::parse_secret_key;
use anyhow::anyhow;
use crate::prelude::Result;
use std::sync::Arc;
use std::time::Duration;
use std::sync::atomic::AtomicU64;
use tokio_util::sync::CancellationToken;
use crate::kes_client::{CertificateSource, KesHttp, kes};
use crate::internal::pkg::{certs, env};
use s3lite_kernel::pkg::envname;
use crate::internal::kms::config::tls;
use crate::internal::kms::config::kes_complete::{expand_endpoints, is_present};
use crate::internal::kms::config::constants::{ENV_KESAPI_KEY, ENV_KES_CLIENT_CERT, ENV_KES_CLIENT_KEY, ENV_KES_CLIENT_PASSWORD, ENV_KES_DEFAULT_KEY, ENV_KES_ENDPOINT, ENV_KES_SERVER_CA, ENV_KMSAPI_KEY, ENV_KMS_DEFAULT_KEY, ENV_KMS_ENCLAVE, ENV_KMS_ENDPOINT, ENV_KMS_SECRET_KEY, ENV_KMS_SECRET_KEY_FILE, REPLICATE_KEY_ID};
use crate::internal::kms::config::ConnectionOptions;

// tls.X509KeyPair: the PEM certificate chain + the (first) PEM private key as DER.
fn x509_key_pair(cert_pem_block: &[u8], key_pem_block: &[u8]) -> Result<tls::Certificate> {
    let certs: std::result::Result<Vec<_>, _> = CertificateDer::pem_slice_iter(cert_pem_block).collect();
    let certs = certs.map_err(|error| anyhow!("tls: failed to parse certificate PEM data: {}", error))?;
    if certs.is_empty() {
        return Err(anyhow!("tls: failed to find any PEM data in certificate input"));
    }
    let key = PrivateKeyDer::from_pem_slice(key_pem_block).map_err(|error| match error {
        rustls_pki_types::pem::Error::NoItemsFound => anyhow!("tls: failed to find any PEM data in key input"),
        error => anyhow!("tls: failed to parse private key PEM data: {}", error),
    })?;
    Ok(tls::Certificate { certificate: certs.into_iter().map(|certificate| certificate.as_ref().to_vec()).collect(), private_key: key.secret_der().to_vec() })
}

// ReplicateKeyID reports whether KMS key IDs should be included when
// replicating objects. It's enabled by default. To disable it, set:
//
//	S3LITE_KMS_REPLICATE_KEYID=off
//
// Some deployments use different KMS clusters with destinct keys on
// each site. Trying to replicate the KMS key ID can cause requests
// to fail in such setups.
pub fn replicate_key_id() -> bool {
    *REPLICATE_KEY_ID
}

// Connect returns a new Conn to a KMS. It uses configuration from the
// environment and returns a:
//
//   - connection to s3.lite KES if the "S3LITE_KMS_KES_ENDPOINT" is present.
//   - connection to a "local" KMS implementation using a static key if the
//     "S3LITE_KMS_SECRET_KEY" or "S3LITE_KMS_SECRET_KEY_FILE" is present.
//
// It returns an error if connecting to the KMS implementation fails,
// e.g. due to incomplete config, or when configurations for multiple
// KMS implementations are present.
pub async fn open_connection(ctx: CancellationToken, options: Option<&ConnectionOptions>) -> Result<Box<KMS>> {
    if !is_present()? {
        return Err(anyhow!("kms: no KMS configuration specified"));
    }
    if env_present(ENV_KES_ENDPOINT) {
        connect_kes(ctx, options)
    } else {
        connect_static_key()
    }
}

// envPresent reports whether the env. variable is set.
fn env_present(key: &str) -> bool {
    s3lite_kernel::pkg::envname::var_os(key).is_some()
}

// newKMS wraps a connection into a KMS with zeroed metrics.
fn new_kms(kind: Type, default_key: String, connection: Box<dyn crate::internal::kms::conn::Conn>) -> Box<KMS> {
    Box::new(KMS {
        type_: kind,
        default_key: default_key,
        conn: connection,
        req_ok: AtomicU64::new(0),
        req_err: AtomicU64::new(0),
        req_fail: AtomicU64::new(0),
        latency_buckets: DEFAULT_LATENCY_BUCKETS.clone(),
        latency: (0..DEFAULT_LATENCY_BUCKETS.len()).map(|_| AtomicU64::new(0)).collect(),
    })
}

// connectKES connects to the KES server configured in the environment.
fn connect_kes(ctx: CancellationToken, options: Option<&ConnectionOptions>) -> Result<Box<KMS>> {
    let raw_endpoint = env::get_value(ENV_KES_ENDPOINT, "");
    if raw_endpoint == "" {
        return Err(anyhow!("kms: no KES server endpoint provided"));
    }
    let endpoints = expand_endpoints(&raw_endpoint)?;
    let certificate = kes_client_certificate_source(&ctx)?;

    let ca_dir = options.map(|options| options.ca_dir.clone()).unwrap_or_default();
    let root_cas = certs::get_root_c_as(&env::get_value(ENV_KES_SERVER_CA, &ca_dir))?;

    let client = Arc::new(kes::Client::new(endpoints, KesHttp::new(root_cas.0, certificate)));

    spawn_kes_default_key_refresh(ctx, client.clone());

    let connection = KesConn { client };
    Ok(new_kms(MIN_KES, env::get_value(ENV_KES_DEFAULT_KEY, ""), Box::new(connection)))
}

// kesClientCertificateSource returns the client certificate source for KES:
// a certificate generated from the API key, or an mTLS key pair reloaded from disk.
fn kes_client_certificate_source(ctx: &CancellationToken) -> Result<CertificateSource> {
    let api_key = env::get_value(ENV_KESAPI_KEY, "");
    if api_key != "" {
        let certificate = kes::generate_certificate(&kes::parse_api_key(&api_key)?);
        return Ok(Box::new(move || certificate.clone()));
    }
    let certificate = certs::new_certificate(&env::get_value(ENV_KES_CLIENT_CERT, ""), &env::get_value(ENV_KES_CLIENT_KEY, ""), load_kes_key_pair)?;
    certificate.watch(&s3lite_ctx::Ctx::from(ctx.clone()), Duration::from_secs(15 * 60), certs::SIGHUP);
    Ok(Box::new(move || certificate.get_value()))
}

// loadKesKeyPair manually loads the certificate and private key into memory.
// We need to check whether the private key is encrypted, and
// if so, decrypt it using the user-provided password.
fn load_kes_key_pair(cert_file: &str, key_file: &str) -> Result<tls::Certificate> {
    let cert_bytes = std::fs::read(cert_file)
        .map_err(|error| anyhow!("Unable to load KES client certificate as specified by the shell environment: {}", error))?;
    let key_bytes = std::fs::read(key_file)
        .map_err(|error| anyhow!("Unable to load KES client private key as specified by the shell environment: {}", error))?;
    let key_bytes = decrypt_kes_key_if_encrypted(key_bytes)?;
    x509_key_pair(&cert_bytes, &key_bytes)
        .map_err(|error| anyhow!("Unable to load KES client certificate as specified by the shell environment: {}", error))
}

// decryptKesKeyIfEncrypted returns the private key PEM, decrypted with the
// configured password if it is a legacy encrypted PEM block.
fn decrypt_kes_key_if_encrypted(key_bytes: Vec<u8>) -> Result<Vec<u8>> {
    // privateKeyPEM, rest := pem.Decode(bytes.TrimSpace(keyBytes))
    let blocks = pem::parse_many(key_bytes.trim_ascii()).unwrap_or_default();
    if blocks.len() > 1 {
        return Err(anyhow!("Unable to load KES client private key as specified by the shell environment: private key contains additional data"));
    }
    // No PEM block at all: tls.X509KeyPair reports it (the reference would dereference a nil
    // block).
    let Some(private_key_pem) = blocks.first() else {
        return Ok(key_bytes);
    };
    // x509.IsEncryptedPEMBlock
    if private_key_pem.headers().get("DEK-Info").is_none() {
        return Ok(key_bytes);
    }
    let password = env::get_value(ENV_KES_CLIENT_PASSWORD, "");
    let decrypted = crate::internal::config::decrypt_legacy_pem(private_key_pem, password.as_bytes())
        .map_err(|error| anyhow!("Unable to decrypt KES client private key as specified by the shell environment: {}", error))?;
    // pem.EncodeToMemory(&pem.Block{Type: privateKeyPEM.Type, Bytes: keyBytes})
    Ok(pem::encode(&pem::Pem::new(private_key_pem.tag(), decrypted)).into_bytes())
}

// spawnKesDefaultKeyRefresh keeps the default key in the KES cache to prevent
// availability issues when s3.lite restarts.
fn spawn_kes_default_key_refresh(ctx: CancellationToken, client: Arc<kes::Client>) {
    tokio::spawn(async move {
        let mut timer = tokio::time::interval(Duration::from_secs(10));
        timer.tick().await; // NewTicker's first tick fires after the period
        let default_key = env::get_value(ENV_KES_DEFAULT_KEY, "");
        loop {
            tokio::select! {
                _ = ctx.cancelled() => {
                    return;
                }
                _ = timer.tick() => {
                    let _ = client.describe_key(&default_key).await;
                }
            }
        }
    });
}

// connectStaticKey builds the built-in KMS from the static key in the environment.
fn connect_static_key() -> Result<Box<KMS>> {
    let secret: String = if env_present(ENV_KMS_SECRET_KEY_FILE) {
        read_static_key_file(&env::get_value(ENV_KMS_SECRET_KEY_FILE, ""))?
    } else {
        env::get_value(ENV_KMS_SECRET_KEY, "")
    };
    parse_secret_key(&secret)
}

// readStaticKeyFile reads the static key file.
fn read_static_key_file(name: &str) -> Result<String> {
    let contents = std::fs::read(name)?;
    Ok(String::from_utf8_lossy(&contents).to_string())
}

// anyEnvPresent reports whether at least one of the
// given env. variables is present.
pub(super) fn any_env_present(vars: &[&str]) -> bool {
    vars.iter().any(|value| envname::var_os(value).is_some())
}

// requireEnv fails if the given env. variable of the named KMS kind is missing.
pub(super) fn require_env(kind: &str, var: &str) -> Result<()> {
    if !any_env_present(&[var]) {
        return Err(anyhow!("kms: incomplete {} configuration: missing '{}'", kind, var));
    }
    Ok(())
}

// dropImplicitStaticKeyEnv unsets S3LITE_KMS_SECRET_KEY and
// S3LITE_KMS_SECRET_KEY_FILE if they are set but empty or contain a path
// which does not exist.
//
// We have to handle a special case for S3LITE_KMS_SECRET_KEY and
// S3LITE_KMS_SECRET_KEY_FILE. The docker image always sets the
// S3LITE_KMS_SECRET_KEY_FILE - either to the argument passed to
// the container or to a default string (e.g. "srv_master_key").
//
// We have to distinguish a explicit config from an implicit. Hence,
// we unset the env. vars if they are set but empty or contain a path
// which does not exist. The downside of this check is that if
// S3LITE_KMS_SECRET_KEY_FILE is set to a path that does not exist,
// the server does not complain and start without a KMS config.
//
// Until the container image changes, this behavior has to be preserved.
pub(super) fn drop_implicit_static_key_env() {
    if any_env_present(&[ENV_KMS_SECRET_KEY]) && envname::var(ENV_KMS_SECRET_KEY).unwrap_or_default() == "" {
        envname::remove_var(ENV_KMS_SECRET_KEY);
    }
    if !any_env_present(&[ENV_KMS_SECRET_KEY_FILE]) {
        return;
    }
    let filename = envname::var(ENV_KMS_SECRET_KEY_FILE).unwrap_or_default();
    if filename == "" {
        envname::remove_var(ENV_KMS_SECRET_KEY_FILE);
    } else if let Err(error) = std::fs::metadata(&filename)
        && error.kind() == std::io::ErrorKind::NotFound
    {
        envname::remove_var(ENV_KMS_SECRET_KEY_FILE);
    }
}

// refuseMinKms fails when a variable of the s3.lite KMS (MinKMS) is set: this build has no client for it.
pub(super) fn refuse_min_kms() -> Result<()> {
    for var in [ENV_KMS_ENDPOINT, ENV_KMS_ENCLAVE, ENV_KMS_DEFAULT_KEY, ENV_KMSAPI_KEY] {
        if any_env_present(&[var]) {
            return Err(anyhow!("kms: '{}' configures the s3.lite KMS, which this build does not support: use KES or a static key", var));
        }
    }
    Ok(())
}

// checkStaticKeyComplete verifies that the static key is configured only once.
pub(super) fn check_static_key_complete() -> Result<()> {
    if any_env_present(&[ENV_KMS_SECRET_KEY]) && any_env_present(&[ENV_KMS_SECRET_KEY_FILE]) {
        return Err(anyhow!(
            "kms: invalid configuration for static KMS key: '{}' and '{}' are present",
            ENV_KMS_SECRET_KEY,
            ENV_KMS_SECRET_KEY_FILE
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "key_kes_tests.rs"]
pub(crate) mod key_kes_tests;

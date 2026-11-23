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
use crate::internal::kms::config::key_kes::{any_env_present, check_static_key_complete, drop_implicit_static_key_env, refuse_min_kms, require_env};
use crate::internal::kms::config::constants::{ENV_KESAPI_KEY, ENV_KES_CLIENT_CERT, ENV_KES_CLIENT_KEY, ENV_KES_CLIENT_PASSWORD, ENV_KES_DEFAULT_KEY, ENV_KES_ENDPOINT, ENV_KES_SERVER_CA, ENV_KMS_SECRET_KEY, ENV_KMS_SECRET_KEY_FILE};

// checkKesAuthComplete verifies the KES authentication method: either an
// API key or a client certificate with its key, never both.
fn check_kes_auth_complete() -> Result<()> {
    if !any_env_present(&[ENV_KES_CLIENT_KEY, ENV_KES_CLIENT_CERT, ENV_KES_CLIENT_PASSWORD]) {
        if !any_env_present(&[ENV_KESAPI_KEY]) {
            return Err(anyhow!("kms: incomplete KES configuration: missing authentication method"));
        }
        return Ok(());
    }
    if any_env_present(&[ENV_KESAPI_KEY]) {
        return Err(anyhow!(
            "kms: invalid KES configuration: '{}' and client certificate are both present",
            ENV_KESAPI_KEY
        ));
    }
    require_env("KES", ENV_KES_CLIENT_CERT)?;
    require_env("KES", ENV_KES_CLIENT_KEY)
}

// checkKesComplete verifies that all required KES variables are present.
fn check_kes_complete() -> Result<()> {
    require_env("KES", ENV_KES_ENDPOINT)?;
    require_env("KES", ENV_KES_DEFAULT_KEY)?;
    check_kes_auth_complete()
}

// IsPresent reports whether a KMS configuration is present.
// It returns an error if multiple KMS configurations are
// present or if one configuration is incomplete.
pub fn is_present() -> Result<bool> {
    // First, check which KES / static key env. variables are present.
    // Only one set, either KES or static key, may be present.
    refuse_min_kms()?;
    let kes_present = any_env_present(&[
        ENV_KES_ENDPOINT,
        ENV_KES_DEFAULT_KEY,
        ENV_KESAPI_KEY,
        ENV_KES_CLIENT_KEY,
        ENV_KES_CLIENT_CERT,
        ENV_KES_CLIENT_PASSWORD,
        ENV_KES_SERVER_CA,
    ]);
    drop_implicit_static_key_env();
    // Now, the static key env. vars are only present if they contain explicit
    // values.
    let static_key_present = any_env_present(&[ENV_KMS_SECRET_KEY, ENV_KMS_SECRET_KEY_FILE]);
    if kes_present && static_key_present {
        return Err(anyhow!("kms: both KES and static-key configuration are present"));
    }

    // Next, we check that all required configuration for the concrete
    // KMS is present.
    // For example, KES requires an endpoint, a default key and
    // authentication credentials. However, a path to CA certificates
    // is optional.
    if static_key_present {
        check_static_key_complete()?;
    } else if kes_present {
        check_kes_complete()?;
    }
    Ok(static_key_present || kes_present)
}

pub fn expand_endpoints(text: &str) -> Result<Vec<String>> {
    let mut endpoints: Vec<String> = Vec::new();
    for endpoint in text.split(',') {
        let endpoint = endpoint.trim();
        if endpoint == "" {
            continue;
        }
        if !ellipses::has_ellipses(&[endpoint]) {
            endpoints.push(endpoint.to_string());
            continue;
        }

        let pattern = match ellipses::find_ellipses_patterns(endpoint) {
            Ok(path) => path,
            Err(error) => return Err(anyhow!("kms: invalid endpoint '{}': {}", endpoint, error)),
        };
        for path in pattern.expand() {
            endpoints.push(path.join(""));
        }
    }
    Ok(endpoints)
}

use crate::internal::kms::conn::{Conn, DEK, Type};
use crate::internal::kms::context::Context;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use crate::internal::kms::Error;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::LazyLock;
use crate::internal::admin_types;
use crate::internal::kms::kms::list_request::ListRequest;
use crate::internal::kms::kms::create_key_request::CreateKeyRequest;
use crate::internal::kms::kms::generate_key_request::GenerateKeyRequest;
use crate::internal::kms::kms::decrypt_request::DecryptRequest;
use crate::internal::kms::kms::mac_request::MACRequest;
use crate::internal::kms::kms::metrics::Metrics;

// KMS is a connection to a key management system.
// It implements various cryptographic operations,
// like data key generation and decryption.
pub struct KMS {
    // Type identifies the KMS implementation. Either,
    // KES or Builtin.
    pub type_: Type,

    // The default key, used for generating new data keys
    // if no explicit GenerateKeyRequest.Name is provided.
    pub default_key: String,

    pub conn: Box<dyn Conn>, // Connection to the KMS

    // Metrics
    pub req_ok: AtomicU64,
    pub req_err: AtomicU64,
    pub req_fail: AtomicU64,
    pub latency_buckets: Vec<Duration>, // expected to be sorted
    pub latency: Vec<AtomicU64>,
}

impl KMS {
// Version returns version information about the KMS.
    //
    // TODO(aead): refactor this API call since it does not account
    // for multiple KMS/KES servers.
    pub async fn version(&self) -> Result<String> {
        let k = self;
        k.conn.version().await
    }

// APIs returns a list of KMS server APIs.
    //
    // TODO(aead): remove this API since it's hardly useful.
    pub async fn ap_is(&self) -> Result<Vec<admin_types::KMSAPI>> {
        let k = self;
        k.conn.ap_is().await
    }

// Metrics returns a current snapshot of the KMS metrics.
    pub async fn metrics(&self) -> Result<Box<Metrics>> {
        let k = self;
        let mut latency: HashMap<Duration, u64> = HashMap::with_capacity(k.latency_buckets.len());
        for (i, bound) in k.latency_buckets.iter().enumerate() {
            latency.insert(*bound, k.latency[i].load(Ordering::SeqCst));
        }

        Ok(Box::new(Metrics {
            req_ok: k.req_ok.load(Ordering::SeqCst),
            req_err: k.req_err.load(Ordering::SeqCst),
            req_fail: k.req_fail.load(Ordering::SeqCst),
            latency: latency,
        }))
    }

// Status returns status information about the KMS.
    //
    // TODO(aead): refactor this API call since it does not account
    // for multiple KMS/KES servers.
    pub async fn status(&self) -> Result<Box<admin_types::KMSStatus>> {
        let k = self;
        let endpoints = k.conn.status().await?;

        Ok(Box::new(admin_types::KMSStatus {
            name: k.type_.string(),
            default_key_id: k.default_key.clone(),
            endpoints: endpoints,
            ..Default::default()
        }))
    }

// CreateKey creates the master key req.Name. It returns
    // ErrKeyExists if the key already exists.
    pub async fn create_key(&self, request: &CreateKeyRequest) -> Result<()> {
        let k = self;
        let start = Instant::now();
        let error = k.conn.create_key(request).await;
        k.update_metrics(error.as_ref().err(), start.elapsed());

        error
    }

// ListKeys returns a list of keys with metadata and a potential
    // next name from where to continue a subsequent listing.
    pub async fn list_keys(&self, request: &mut ListRequest) -> Result<(Vec<admin_types::KMSKeyInfo>, String)> {
        let k = self;
        if request.prefix == "*" {
            request.prefix = String::new();
        }
        k.conn.list_keys(request).await
    }

// GenerateKey generates a new data key using the master key req.Name.
    // It returns ErrKeyNotFound if the key does not exist. If req.Name is
    // empty, the KMS default key is used.
    pub async fn generate_key(&self, request: &mut GenerateKeyRequest) -> Result<DEK> {
        let k = self;
        if request.name == "" {
            request.name = k.default_key.clone();
        }

        let start = Instant::now();
        let dek = k.conn.generate_key(request).await;
        k.update_metrics(dek.as_ref().err(), start.elapsed());

        dek
    }

// Decrypt decrypts a ciphertext using the master key req.Name.
    // It returns ErrKeyNotFound if the key does not exist.
    pub async fn decrypt(&self, request: &DecryptRequest) -> Result<Vec<u8>> {
        let k = self;
        let start = Instant::now();
        let plaintext = k.conn.decrypt(request).await;
        k.update_metrics(plaintext.as_ref().err(), start.elapsed());

        plaintext
    }

// MAC generates the checksum of the given req.Message using the key
    // with the req.Name at the KMS.
    pub async fn mac(&self, request: &mut MACRequest) -> Result<Vec<u8>> {
        let k = self;
        if request.name == "" {
            request.name = k.default_key.clone();
        }

        let start = Instant::now();
        let mac = k.conn.mac(request).await;
        k.update_metrics(mac.as_ref().err(), start.elapsed());

        mac
    }

pub(crate) fn update_metrics(&self, err: Option<&anyhow::Error>, latency: Duration) {
        let k = self;
        // First, update the latency histogram
        // Therefore, find the first bucket that holds the counter for
        // requests with a latency at least as large as the given request
        // latency and update its and all subsequent counters.
        let bucket = k.latency_buckets.iter().position(|bound| latency < *bound);
        let bucket: usize = bucket.unwrap_or(k.latency_buckets.len().saturating_sub(1));
        for i in bucket..k.latency.len() {
            k.latency[i].fetch_add(1, Ordering::SeqCst);
        }

        // Next, update the request counters
        let Some(err) = err else {
            k.req_ok.fetch_add(1, Ordering::SeqCst);
            return;
        };

        if let Some(s3_err) = s3lite_errkit::find::<_, Error>(&err)
            && s3_err.code >= i32::from(http::StatusCode::INTERNAL_SERVER_ERROR.as_u16()) {
                k.req_fail.fetch_add(1, Ordering::SeqCst);
                return;
            }
        k.req_err.fetch_add(1, Ordering::SeqCst);
    }
}

//! PORT OF go-src/internal/kms/stub.go (125 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use super::conn::Conn;

// Copyright (c) 2015-2024 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

 // kms::Error (shadows prelude::Error)
use std::sync::atomic::AtomicU64;
use chrono::TimeZone;
use std::sync::LazyLock;
use parking_lot::Mutex as PLMutex;
use crate::internal::admin_types;
use crate::internal::pkg::wildcard;

// StubCreatedAt is a constant timestamp for testing
pub(crate) static STUB_CREATED_AT: LazyLock<Timestamp> =
    LazyLock::new(|| Timestamp(chrono::Utc.with_ymd_and_hms(2024, 1, 1, 15, 0, 0).unwrap()));
// StubCreatedBy is a constant created identity for testing
pub static STUB_CREATED_BY: &str = "s3.lite";

// NewStub returns a stub of KMS for testing
pub fn new_stub(default_key_name: &str) -> Box<KMS> {
    Box::new(KMS {
        type_: BUILTIN,
        default_key: default_key_name.to_string(),
        req_ok: AtomicU64::new(0),
        req_err: AtomicU64::new(0),
        req_fail: AtomicU64::new(0),
        latency_buckets: DEFAULT_LATENCY_BUCKETS.clone(),
        latency: (0..DEFAULT_LATENCY_BUCKETS.len()).map(|_| AtomicU64::new(0)).collect(),
        conn: Box::new(StubKMS {
            key_names: PLMutex::new(vec![default_key_name.to_string()]),
        }),
    })
}

// StubKMS is a KMS implementation for tests
// TODO(port): KeyNames is behind a Mutex because CreateKey mutates it through &self.
pub(crate) struct StubKMS {
    pub key_names: PLMutex<Vec<String>>,
}

// NOTE: context.Context parameters are dropped (see PORTING.md).
#[async_trait::async_trait]
impl Conn for StubKMS {
    // Version returns the type of the KMS.
    async fn version(&self) -> Result<String> {
        Ok("stub".to_string())
    }

    // APIs returns supported APIs
    async fn ap_is(&self) -> Result<Vec<admin_types::KMSAPI>> {
        Ok(vec![admin_types::KMSAPI {
            method: "GET".to_string(), // http.MethodGet
            path: "stub/path".to_string(),
            ..Default::default()
        }])
    }

    // Status returns a set of endpoints and their KMS status.
    async fn status(&self) -> Result<HashMap<String, admin_types::ItemState>> {
        let mut m = HashMap::new();
        m.insert("127.0.0.1".to_string(), admin_types::ITEM_ONLINE);
        Ok(m)
    }

    // ListKeys returns a list of keys with metadata.
    async fn list_keys(&self, request: &ListRequest) -> Result<(Vec<admin_types::KMSKeyInfo>, String)> {
        let s = self;
        let mut matches: Vec<admin_types::KMSKeyInfo> = Vec::new();
        let mut prefix = request.prefix.clone();
        if prefix == "" {
            prefix = "*".to_string();
        }
        // TODO(port): Go mutates req.Prefix in place; req is shared & immutable here
        for key_name in s.key_names.lock().iter() {
            if wildcard::match_as_pattern_prefix(&prefix, key_name) {
                matches.push(admin_types::KMSKeyInfo {
                    name: key_name.clone(),
                    created_at: *STUB_CREATED_AT,
                    created_by: STUB_CREATED_BY.to_string(),
                });
            }
        }

        Ok((matches, String::new()))
    }

    // CreateKey creates a new key with the given name.
    async fn create_key(&self, request: &CreateKeyRequest) -> Result<()> {
        let s = self;
        if s.contains_key_name(&request.name) {
            return Err(ERR_KEY_EXISTS.into());
        }
        s.key_names.lock().push(request.name.clone());
        Ok(())
    }

    // GenerateKey is a non-functional stub.
    async fn generate_key(&self, request: &GenerateKeyRequest) -> Result<DEK> {
        let s = self;
        if !s.contains_key_name(&request.name) {
            return Err(ERR_KEY_NOT_FOUND.into());
        }
        Ok(DEK {
            key_id: request.name.clone(),
            version: 0,
            plaintext: b"stubplaincharswhichare32bytelong".to_vec(),
            ciphertext: b"stubplaincharswhichare32bytelong".to_vec(),
        })
    }

    // Decrypt is a non-functional stub.
    async fn decrypt(&self, request: &DecryptRequest) -> Result<Vec<u8>> {
        Ok(request.ciphertext.clone())
    }

    // MAC is a non-functional stub.
    async fn mac(&self, m: &MACRequest) -> Result<Vec<u8>> {
        Ok(m.message.clone())
    }
}

impl StubKMS {
    // containsKeyName returns true if the given key name exists in the stub KMS.
    pub(crate) fn contains_key_name(&self, key_name: &str) -> bool {
        self.key_names.lock().iter().any(|k| k == key_name)
    }
}

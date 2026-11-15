//! PORT OF go-src/internal/kms/stub.go (125 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use super::conn::conn;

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

use super::Error; // kms::Error (shadows prelude::Error)
use std::sync::atomic::AtomicU64;
use chrono::TimeZone;
use once_cell::sync::Lazy;
use parking_lot::Mutex as PLMutex;
use crate::internal::madmin;
use crate::internal::pkg::wildcard;

// StubCreatedAt is a constant timestamp for testing
pub static StubCreatedAt: Lazy<crate::domain::kernel::gotime::Time> =
    Lazy::new(|| crate::domain::kernel::gotime::Time(chrono::Utc.with_ymd_and_hms(2024, 1, 1, 15, 0, 0).unwrap()));
// StubCreatedBy is a constant created identity for testing
pub static StubCreatedBy: &str = "s3.lite";

// NewStub returns a stub of KMS for testing
pub fn NewStub(defaultKeyName: &str) -> Box<KMS> {
    Box::new(KMS {
        Type: Builtin,
        DefaultKey: defaultKeyName.to_string(),
        reqOK: AtomicU64::new(0),
        reqErr: AtomicU64::new(0),
        reqFail: AtomicU64::new(0),
        latencyBuckets: defaultLatencyBuckets.clone(),
        latency: (0..defaultLatencyBuckets.len()).map(|_| AtomicU64::new(0)).collect(),
        conn: Box::new(StubKMS {
            KeyNames: PLMutex::new(vec![defaultKeyName.to_string()]),
        }),
    })
}

// StubKMS is a KMS implementation for tests
// TODO(port): KeyNames is behind a Mutex because CreateKey mutates it through &self.
pub struct StubKMS {
    pub KeyNames: PLMutex<Vec<String>>,
}

// NOTE: context.Context parameters are dropped (see PORTING.md).
#[async_trait::async_trait]
impl conn for StubKMS {
    // Version returns the type of the KMS.
    async fn Version(&self) -> Result<String> {
        Ok("stub".to_string())
    }

    // APIs returns supported APIs
    async fn APIs(&self) -> Result<Vec<madmin::KMSAPI>> {
        Ok(vec![madmin::KMSAPI {
            Method: "GET".to_string(), // http.MethodGet
            Path: "stub/path".to_string(),
            ..Default::default()
        }])
    }

    // Status returns a set of endpoints and their KMS status.
    async fn Status(&self) -> Result<HashMap<String, madmin::ItemState>> {
        let mut m = HashMap::new();
        m.insert("127.0.0.1".to_string(), madmin::ItemOnline);
        Ok(m)
    }

    // ListKeys returns a list of keys with metadata.
    async fn ListKeys(&self, req: &ListRequest) -> Result<(Vec<madmin::KMSKeyInfo>, String)> {
        let s = self;
        let mut matches: Vec<madmin::KMSKeyInfo> = Vec::new();
        let mut prefix = req.Prefix.clone();
        if prefix == "" {
            prefix = "*".to_string();
        }
        // TODO(port): Go mutates req.Prefix in place; req is shared & immutable here
        for keyName in s.KeyNames.lock().iter() {
            if wildcard::MatchAsPatternPrefix(&prefix, keyName) {
                matches.push(madmin::KMSKeyInfo {
                    Name: keyName.clone(),
                    CreatedAt: *StubCreatedAt,
                    CreatedBy: StubCreatedBy.to_string(),
                });
            }
        }

        Ok((matches, String::new()))
    }

    // CreateKey creates a new key with the given name.
    async fn CreateKey(&self, req: &CreateKeyRequest) -> Result<()> {
        let s = self;
        if s.containsKeyName(&req.Name) {
            return Err(ErrKeyExists.into());
        }
        s.KeyNames.lock().push(req.Name.clone());
        Ok(())
    }

    // GenerateKey is a non-functional stub.
    async fn GenerateKey(&self, req: &GenerateKeyRequest) -> Result<DEK> {
        let s = self;
        if !s.containsKeyName(&req.Name) {
            return Err(ErrKeyNotFound.into());
        }
        Ok(DEK {
            KeyID: req.Name.clone(),
            Version: 0,
            Plaintext: b"stubplaincharswhichare32bytelong".to_vec(),
            Ciphertext: b"stubplaincharswhichare32bytelong".to_vec(),
        })
    }

    // Decrypt is a non-functional stub.
    async fn Decrypt(&self, req: &DecryptRequest) -> Result<Vec<u8>> {
        Ok(req.Ciphertext.clone())
    }

    // MAC is a non-functional stub.
    async fn MAC(&self, m: &MACRequest) -> Result<Vec<u8>> {
        Ok(m.Message.clone())
    }
}

impl StubKMS {
    // containsKeyName returns true if the given key name exists in the stub KMS.
    pub fn containsKeyName(&self, keyName: &str) -> bool {
        self.KeyNames.lock().iter().any(|k| k == keyName)
    }
}

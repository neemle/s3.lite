//! PORT OF go-src/internal/kms/kes.go (273 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Copyright (c) 2015-2021 MinIO, Inc.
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
use crate::kms_go::kes; // kms-go/kes
use super::conn::conn;
use crate::vendor::net_http::{StatusInternalServerError, StatusNotImplemented};
use crate::internal::madmin;

// NOTE: context.Context parameters are dropped (see PORTING.md).
pub struct kesConn {
    pub defaultKeyID: String,
    pub client: Arc<kes::Client>,
}

#[async_trait::async_trait]
impl conn for kesConn {
    async fn Version(&self) -> Result<String> {
        self.client.Version().await
    }

    async fn APIs(&self) -> Result<Vec<madmin::KMSAPI>> {
        let c = self;
        let APIs = match c.client.APIs().await {
            Ok(a) => a,
            Err(err) => {
                if s3lite_errkit::has(&err, &kes::ErrNotAllowed) {
                    return Err(ErrPermission.into());
                }
                return Err(Error {
                    Code: StatusInternalServerError,
                    APICode: "kms:InternalError",
                    Err: "failed to list KMS APIs",
                    Cause: Some(err.to_string()),
                }
                .into());
            }
        };

        let mut list: Vec<madmin::KMSAPI> = Vec::with_capacity(APIs.len());
        for api in APIs.iter() {
            list.push(madmin::KMSAPI {
                Method: api.Method.clone(),
                Path: api.Path.clone(),
                MaxBody: api.MaxBody,
                Timeout: api.Timeout.as_secs() as i64, // Truncate(time.Second).Seconds()
            });
        }
        Ok(list)
    }

    // Stat returns the current KES status containing a
    // list of KES endpoints and the default key ID.
    async fn Status(&self) -> Result<HashMap<String, madmin::ItemState>> {
        let c = self;
        if c.client.Endpoints.len() == 1 {
            if let Err(err) = c.client.Status().await {
                if errors_Is(&err, &"context canceled") || errors_Is(&err, &"context deadline exceeded") {
                    return Err(err);
                }
                if s3lite_errkit::has(&err, &kes::ErrNotAllowed) {
                    return Err(ErrPermission.into());
                }

                let mut m = HashMap::new();
                m.insert(c.client.Endpoints[0].clone(), madmin::ItemOffline);
                return Ok(m);
            }
            let mut m = HashMap::new();
            m.insert(c.client.Endpoints[0].clone(), madmin::ItemOnline);
            return Ok(m);
        }

        struct Result_ {
            Endpoint: String,
            ItemState: madmin::ItemState,
        }

        let mut wg = tokio::task::JoinSet::new();
        let mut results: Vec<Option<Result_>> = Vec::new();
        for _ in 0..c.client.Endpoints.len() {
            results.push(None);
        }
        for i in 0..c.client.Endpoints.len() {
            let endpoint = c.client.Endpoints[i].clone();
            let httpClient = c.client.HTTPClient.clone();
            wg.spawn(async move {
                let client = kes::Client {
                    Endpoints: vec![endpoint.clone()],
                    HTTPClient: httpClient,
                    ..Default::default()
                };

                let item: madmin::ItemState;
                match client.Status().await { Ok(_) => {
                    item = madmin::ItemOnline;
                } _ => {
                    item = madmin::ItemOffline;
                }}
                (i, Result_ { Endpoint: endpoint, ItemState: item })
            });
        }
        while let Some(r) = wg.join_next().await {
            if let Ok((i, r)) = r {
                results[i] = Some(r);
            }
        }

        let mut status: HashMap<String, madmin::ItemState> = HashMap::with_capacity(results.len());
        for r in results.into_iter().flatten() {
            if r.ItemState == madmin::ItemOnline {
                status.insert(r.Endpoint, madmin::ItemOnline);
            } else {
                status.insert(r.Endpoint, madmin::ItemOffline);
            }
        }
        Ok(status)
    }

    async fn ListKeys(&self, req: &ListRequest) -> Result<(Vec<madmin::KMSKeyInfo>, String)> {
        let c = self;
        let (names, continueAt) = c.client.ListKeys(&req.Prefix, req.Limit).await?;
        let mut keyInfos: Vec<madmin::KMSKeyInfo> = (0..names.len()).map(|_| Default::default()).collect();
        for i in 0..names.len() {
            keyInfos[i].Name = names[i].clone();
        }
        Ok((keyInfos, continueAt))
    }

    // CreateKey tries to create a new key at the KMS with the
    // given key ID.
    //
    // If the a key with the same keyID already exists then
    // CreateKey returns kes.ErrKeyExists.
    async fn CreateKey(&self, req: &CreateKeyRequest) -> Result<()> {
        let c = self;
        if let Err(err) = c.client.CreateKey(&req.Name).await {
            if s3lite_errkit::has(&err, &kes::ErrKeyExists) {
                return Err(ErrKeyExists.into());
            }
            if s3lite_errkit::has(&err, &kes::ErrNotAllowed) {
                return Err(ErrPermission.into());
            }
            return Err(errKeyCreationFailed(err).into());
        }
        Ok(())
    }

    // GenerateKey generates a new data encryption key using
    // the key at the KES server referenced by the key ID.
    //
    // The default key ID will be used if keyID is empty.
    //
    // The context is associated and tied to the generated DEK.
    // The same context must be provided when the generated
    // key should be decrypted.
    async fn GenerateKey(&self, req: &GenerateKeyRequest) -> Result<DEK> {
        let c = self;
        let aad = req.AssociatedData.MarshalText()?;

        let mut name = req.Name.clone();
        if name == "" {
            name = c.defaultKeyID.clone();
        }

        let dek = match c.client.GenerateKey(&name, &aad).await {
            Ok(d) => d,
            Err(err) => {
                if s3lite_errkit::has(&err, &kes::ErrKeyNotFound) {
                    return Err(ErrKeyNotFound.into());
                }
                if s3lite_errkit::has(&err, &kes::ErrNotAllowed) {
                    return Err(ErrPermission.into());
                }
                return Err(errKeyGenerationFailed(err).into());
            }
        };
        Ok(DEK {
            KeyID: name,
            Plaintext: dek.Plaintext,
            Ciphertext: dek.Ciphertext,
            ..Default::default()
        })
    }

    // DecryptKey decrypts the ciphertext with the key at the KES
    // server referenced by the key ID. The context must match the
    // context value used to generate the ciphertext.
    async fn Decrypt(&self, req: &DecryptRequest) -> Result<Vec<u8>> {
        let c = self;
        let aad = req.AssociatedData.MarshalText()?;

        let plaintext = match c.client.Decrypt(&req.Name, &req.Ciphertext, &aad).await {
            Ok(p) => p,
            Err(err) => {
                // TODO(port): if ctx.Err() != nil { return nil, ctx.Err() } (context dropped)
                if s3lite_errkit::has(&err, &kes::ErrKeyNotFound) {
                    return Err(ErrKeyNotFound.into());
                }
                if s3lite_errkit::has(&err, &kes::ErrDecrypt) {
                    return Err(ErrDecrypt.into());
                }
                if s3lite_errkit::has(&err, &kes::ErrNotAllowed) {
                    return Err(ErrPermission.into());
                }
                return Err(errDecryptionFailed(err).into());
            }
        };
        Ok(plaintext)
    }

    // MAC generates the checksum of the given req.Message using the key
    // with the req.Name at the KMS.
    async fn MAC(&self, req: &MACRequest) -> Result<Vec<u8>> {
        let c = self;
        let mac = match c.client.HMAC(&req.Name, &req.Message).await {
            Ok(m) => m,
            Err(err) => {
                if s3lite_errkit::has(&err, &kes::ErrKeyNotFound) {
                    return Err(ErrKeyNotFound.into());
                }
                if s3lite_errkit::has(&err, &kes::ErrNotAllowed) {
                    return Err(ErrPermission.into());
                }
                if let Some(kErr) = s3lite_errkit::find::<_, kes::Error>(&err) {
                    if kErr.Status() == StatusNotImplemented {
                        return Err(ErrNotSupported.into());
                    }
                }
                // Go falls through and returns (nil mac, nil error) here.
                Vec::new()
            }
        };
        Ok(mac)
    }
}

impl kesConn {
    // DeleteKey deletes a key at the KMS with the given key ID.
    // Please note that is a dangerous operation.
    // Once a key has been deleted all data that has been encrypted with it cannot be decrypted
    // anymore, and therefore, is lost.
    pub async fn DeleteKey(&self, req: &DeleteKeyRequest) -> Result<()> {
        let c = self;
        if let Err(err) = c.client.DeleteKey(&req.Name).await {
            if s3lite_errkit::has(&err, &kes::ErrKeyNotFound) {
                return Err(ErrKeyNotFound.into());
            }
            if s3lite_errkit::has(&err, &kes::ErrNotAllowed) {
                return Err(ErrPermission.into());
            }
            return Err(errKeyDeletionFailed(err).into());
        }
        Ok(())
    }

    // ImportKey imports a cryptographic key into the KMS.
    pub async fn ImportKey(&self, keyID: &str, bytes: &[u8]) -> Result<()> {
        let c = self;
        c.client
            .ImportKey(keyID, &kes::ImportKeyRequest { Key: bytes.to_vec() })
            .await
    }

    // EncryptKey Encrypts and authenticates a (small) plaintext with the cryptographic key
    // The plaintext must not exceed 1 MB
    pub async fn EncryptKey(&self, keyID: &str, plaintext: &[u8], ctx: &Context) -> Result<Vec<u8>> {
        let c = self;
        let ctxBytes = ctx.MarshalText()?;
        c.client.Encrypt(keyID, plaintext, &ctxBytes).await
    }
}

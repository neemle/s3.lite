//! PORT OF go-src/internal/kms/kes.go (273 lines)
#![warn(unused_must_use)]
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
use super::conn::Conn;
use crate::internal::admin_types;

// NOTE: context.Context parameters are dropped (see PORTING.md).
pub(crate) struct KesConn {
    pub default_key_id: String,
    pub client: Arc<kes::Client>,
}

// singleEndpointStatus reports the state of the only KES endpoint.
async fn single_endpoint_status(client: &kes::Client) -> Result<HashMap<String, admin_types::ItemState>> {
    let state = match client.status().await {
        Ok(_) => admin_types::ITEM_ONLINE,
        Err(error) => {
            if error_matches(&error, &"context canceled") || error_matches(&error, &"context deadline exceeded") {
                return Err(error);
            }
            if s3lite_errkit::has(&error, &kes::ERR_NOT_ALLOWED) {
                return Err(ERR_PERMISSION.into());
            }
            admin_types::ITEM_OFFLINE
        }
    };
    let mut m = HashMap::new();
    m.insert(client.endpoints[0].clone(), state);
    Ok(m)
}

// multiEndpointStatus probes every KES endpoint concurrently.
async fn multi_endpoint_status(client: &kes::Client) -> HashMap<String, admin_types::ItemState> {
    let mut wg = tokio::task::JoinSet::new();
    let mut results: Vec<Option<(String, admin_types::ItemState)>> = Vec::new();
    results.resize_with(client.endpoints.len(), || None);
    for (i, endpoint) in client.endpoints.iter().cloned().enumerate() {
        let http_client = client.http_client.clone();
        wg.spawn(async move {
            let probe = kes::Client {
                endpoints: vec![endpoint.clone()],
                http_client: http_client,
                ..Default::default()
            };
            let item = if probe.status().await.is_ok() { admin_types::ITEM_ONLINE } else { admin_types::ITEM_OFFLINE };
            (i, (endpoint, item))
        });
    }
    while let Some(r) = wg.join_next().await {
        if let Ok((i, r)) = r {
            results[i] = Some(r);
        }
    }

    let mut status: HashMap<String, admin_types::ItemState> = HashMap::with_capacity(results.len());
    for (endpoint, state) in results.into_iter().flatten() {
        status.insert(endpoint, state);
    }
    status
}

#[async_trait::async_trait]
impl Conn for KesConn {
    async fn version(&self) -> Result<String> {
        self.client.version().await
    }

    async fn ap_is(&self) -> Result<Vec<admin_types::KMSAPI>> {
        let c = self;
        let ap_is = match c.client.ap_is().await {
            Ok(a) => a,
            Err(err) => {
                if s3lite_errkit::has(&err, &kes::ERR_NOT_ALLOWED) {
                    return Err(ERR_PERMISSION.into());
                }
                return Err(Error {
                    code: i32::from(http::StatusCode::INTERNAL_SERVER_ERROR.as_u16()),
                    api_code: "kms:InternalError",
                    err: "failed to list KMS APIs",
                    cause: Some(err.to_string()),
                }
                .into());
            }
        };

        let mut list: Vec<admin_types::KMSAPI> = Vec::with_capacity(ap_is.len());
        for api in ap_is.iter() {
            list.push(admin_types::KMSAPI {
                method: api.method.clone(),
                path: api.path.clone(),
                max_body: api.max_body,
                timeout: api.timeout.as_secs() as i64, // Truncate(time.Second).Seconds()
            });
        }
        Ok(list)
    }

    // Stat returns the current KES status containing a
    // list of KES endpoints and the default key ID.
    async fn status(&self) -> Result<HashMap<String, admin_types::ItemState>> {
        let c = self;
        if c.client.endpoints.len() == 1 {
            return single_endpoint_status(&c.client).await;
        }
        Ok(multi_endpoint_status(&c.client).await)
    }

    async fn list_keys(&self, request: &ListRequest) -> Result<(Vec<admin_types::KMSKeyInfo>, String)> {
        let c = self;
        let (names, continue_at) = c.client.list_keys(&request.prefix, request.limit).await?;
        let mut key_infos: Vec<admin_types::KMSKeyInfo> = (0..names.len()).map(|_| Default::default()).collect();
        for i in 0..names.len() {
            key_infos[i].name = names[i].clone();
        }
        Ok((key_infos, continue_at))
    }

    // CreateKey tries to create a new key at the KMS with the
    // given key ID.
    //
    // If the a key with the same keyID already exists then
    // CreateKey returns kes.ErrKeyExists.
    async fn create_key(&self, request: &CreateKeyRequest) -> Result<()> {
        let c = self;
        if let Err(error) = c.client.create_key(&request.name).await {
            if s3lite_errkit::has(&error, &kes::ERR_KEY_EXISTS) {
                return Err(ERR_KEY_EXISTS.into());
            }
            if s3lite_errkit::has(&error, &kes::ERR_NOT_ALLOWED) {
                return Err(ERR_PERMISSION.into());
            }
            return Err(err_key_creation_failed(error).into());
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
    async fn generate_key(&self, request: &GenerateKeyRequest) -> Result<DEK> {
        let c = self;
        let aad = request.associated_data.marshal_text()?;

        let mut name = request.name.clone();
        if name == "" {
            name = c.default_key_id.clone();
        }

        let dek = match c.client.generate_key(&name, &aad).await {
            Ok(d) => d,
            Err(error) => {
                if s3lite_errkit::has(&error, &kes::ERR_KEY_NOT_FOUND) {
                    return Err(ERR_KEY_NOT_FOUND.into());
                }
                if s3lite_errkit::has(&error, &kes::ERR_NOT_ALLOWED) {
                    return Err(ERR_PERMISSION.into());
                }
                return Err(err_key_generation_failed(error).into());
            }
        };
        Ok(DEK {
            key_id: name,
            plaintext: dek.plaintext,
            ciphertext: dek.ciphertext,
            ..Default::default()
        })
    }

    // DecryptKey decrypts the ciphertext with the key at the KES
    // server referenced by the key ID. The context must match the
    // context value used to generate the ciphertext.
    async fn decrypt(&self, request: &DecryptRequest) -> Result<Vec<u8>> {
        let c = self;
        let aad = request.associated_data.marshal_text()?;

        let plaintext = match c.client.decrypt(&request.name, &request.ciphertext, &aad).await {
            Ok(p) => p,
            Err(error) => {
                // TODO(port): if ctx.Err() != nil { return nil, ctx.Err() } (context dropped)
                if s3lite_errkit::has(&error, &kes::ERR_KEY_NOT_FOUND) {
                    return Err(ERR_KEY_NOT_FOUND.into());
                }
                if s3lite_errkit::has(&error, &kes::ERR_DECRYPT) {
                    return Err(ERR_DECRYPT.into());
                }
                if s3lite_errkit::has(&error, &kes::ERR_NOT_ALLOWED) {
                    return Err(ERR_PERMISSION.into());
                }
                return Err(err_decryption_failed(error).into());
            }
        };
        Ok(plaintext)
    }

    // MAC generates the checksum of the given req.Message using the key
    // with the req.Name at the KMS.
    async fn mac(&self, request: &MACRequest) -> Result<Vec<u8>> {
        let c = self;
        let mac = match c.client.hmac(&request.name, &request.message).await {
            Ok(m) => m,
            Err(err) => {
                if s3lite_errkit::has(&err, &kes::ERR_KEY_NOT_FOUND) {
                    return Err(ERR_KEY_NOT_FOUND.into());
                }
                if s3lite_errkit::has(&err, &kes::ERR_NOT_ALLOWED) {
                    return Err(ERR_PERMISSION.into());
                }
                if let Some(k_err) = s3lite_errkit::find::<_, kes::Error>(&err)
                    && k_err.status() == i32::from(http::StatusCode::NOT_IMPLEMENTED.as_u16()) {
                        return Err(ERR_NOT_SUPPORTED.into());
                    }
                // Go falls through and returns (nil mac, nil error) here.
                Vec::new()
            }
        };
        Ok(mac)
    }
}

impl KesConn {

}

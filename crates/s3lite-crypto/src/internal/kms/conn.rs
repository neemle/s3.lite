//! PORT OF go-src/internal/kms/conn.go (167 lines)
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

use std::collections::HashMap;
use crate::internal::admin_types;
use super::Error; // kms::Error (shadows prelude::Error)

// conn represents a connection to a KMS implementation.
// It's implemented by the MinKMS and KES client wrappers
// and the static / single key KMS.
//
// NOTE: context.Context parameters are dropped.
#[async_trait::async_trait]
pub trait Conn: Send + Sync {
    // Version returns version information about the KMS.
    //
    // TODO(aead): refactor this API call. It does not account
    // for multiple endpoints.
    async fn version(&self) -> Result<String>;

    // APIs returns a list of APIs supported by the KMS server.
    //
    // TODO(aead): remove this API call. It's hardly useful.
    async fn ap_is(&self) -> Result<Vec<admin_types::KMSAPI>>;

    // Stat returns the current KMS status.
    async fn status(&self) -> Result<HashMap<String, admin_types::ItemState>>;

    // CreateKey creates a new key at the KMS with the given key ID.
    async fn create_key(&self, request: &CreateKeyRequest) -> Result<()>;

    async fn list_keys(&self, request: &ListRequest) -> Result<(Vec<admin_types::KMSKeyInfo>, String)>;

    // GenerateKey generates a new data encryption key using the
    // key referenced by the key ID.
    //
    // The KMS may use a default key if the key ID is empty.
    // GenerateKey returns an error if the referenced key does
    // not exist.
    //
    // The context is associated and tied to the generated DEK.
    // The same context must be provided when the generated key
    // should be decrypted. Therefore, it is the callers
    // responsibility to remember the corresponding context for
    // a particular DEK. The context may be nil.
    async fn generate_key(&self, request: &GenerateKeyRequest) -> Result<DEK>;

    // DecryptKey decrypts the ciphertext with the key referenced
    // by the key ID. The context must match the context value
    // used to generate the ciphertext.
    async fn decrypt(&self, request: &DecryptRequest) -> Result<Vec<u8>>;

    // MAC generates the checksum of the given req.Message using the key
    // with the req.Name at the KMS.
    async fn mac(&self, request: &MACRequest) -> Result<Vec<u8>>;
}

// compiler checks
// var ( _ conn = (*kmsConn)(nil); _ conn = (*kesConn)(nil); _ conn = secretKey{} )
const _: () = {
    fn _assert_conn<T: Conn>() {}
    fn _checks() {
        _assert_conn::<KmsConn>();
        _assert_conn::<KesConn>();
        _assert_conn::<SecretKey>();
    }
};

// Supported KMS types
pub const MIN_KMS: Type = Type(1); // s3.lite KMS
pub const MIN_KES: Type = Type(2); // s3.lite MinKES
pub const BUILTIN: Type = Type(3); // Builtin single key KMS implementation

// Type identifies the KMS type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Type(pub u32);

impl Type {
    // String returns the Type's string representation
    pub fn string(&self) -> String {
        match *self {
            MIN_KMS => "s3.lite KMS".to_string(),
            MIN_KES => "s3.lite KES".to_string(),
            BUILTIN => "s3.lite builtin".to_string(),
            _ => format!("!INVALID:{}", self.0 as i64),
        }
    }
}

impl std::fmt::Display for Type {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}

// Status describes the current state of a KMS.
#[derive(Debug, Clone, Default)]
pub struct Status {
    pub online: HashMap<String, ()>,
    pub offline: HashMap<String, Error>,
}

// DEK is a data encryption key. It consists of a
// plaintext-ciphertext pair and the ID of the key
// used to generate the ciphertext.
//
// The plaintext can be used for cryptographic
// operations - like encrypting some data. The
// ciphertext is the encrypted version of the
// plaintext data and can be stored on untrusted
// storage.
#[derive(Debug, Clone, Default)]
pub struct DEK {
    pub key_id: String,      // Name of the master key
    pub version: i64,       // Version of the master key (MinKMS only)
    pub plaintext: Vec<u8>, // Paintext of the data encryption key
    pub ciphertext: Vec<u8>, // Ciphertext of the data encryption key
}

// var ( _ encoding.TextMarshaler = (*DEK)(nil); _ encoding.TextUnmarshaler = (*DEK)(nil) )

mod b64bytes {
    use base64::Engine;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &Vec<u8>, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&base64::engine::general_purpose::STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let encoded: Option<String> = Option::deserialize(deserializer)?;
        match encoded {
            None => Ok(Vec::new()),
            Some(encoded) => base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .map_err(serde::de::Error::custom),
        }
    }
}

impl DEK {
    // MarshalText encodes the DEK's key ID and ciphertext
    // as JSON.
    pub fn marshal_text(&self) -> Result<Vec<u8>> {
        #[derive(Serialize)]
        struct JSON {
            #[serde(rename = "keyid")]
            key_id: String,
            #[serde(rename = "version", skip_serializing_if = "is_zero_u32")]
            version: u32,
            #[serde(rename = "ciphertext", serialize_with = "b64bytes::serialize")]
            ciphertext: Vec<u8>,
        }
        fn is_zero_u32(value: &u32) -> bool {
            *value == 0
        }
        Ok(serde_json::to_vec(&JSON {
            key_id: self.key_id.clone(),
            version: self.version as u32,
            ciphertext: self.ciphertext.clone(),
        })?)
    }

    // UnmarshalText tries to decode text as JSON representation
    // of a DEK and sets DEK's key ID and ciphertext to the
    // decoded values.
    //
    // It sets DEK's plaintext to nil.
    pub fn unmarshal_text(&mut self, text: &[u8]) -> Result<()> {
        #[derive(Deserialize, Default)]
        struct JSON {
            #[serde(rename = "keyid", default)]
            key_id: String,
            #[serde(rename = "version", default)]
            version: u32,
            #[serde(rename = "ciphertext", default, deserialize_with = "b64bytes::deserialize")]
            ciphertext: Vec<u8>,
        }
        let json: JSON = serde_json::from_slice(text)?;
        self.key_id = json.key_id;
        self.version = json.version as i64;
        self.plaintext = Vec::new();
        self.ciphertext = json.ciphertext;
        Ok(())
    }
}

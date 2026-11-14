//! PORT OF go-src/internal/kms/conn.go (167 lines)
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

use std::collections::HashMap;
use crate::internal::madmin;
use super::Error; // kms::Error (shadows prelude::Error)

// conn represents a connection to a KMS implementation.
// It's implemented by the MinKMS and KES client wrappers
// and the static / single key KMS.
//
// NOTE: context.Context parameters are dropped.
#[async_trait::async_trait]
pub trait conn: Send + Sync {
    // Version returns version information about the KMS.
    //
    // TODO(aead): refactor this API call. It does not account
    // for multiple endpoints.
    async fn Version(&self) -> Result<String>;

    // APIs returns a list of APIs supported by the KMS server.
    //
    // TODO(aead): remove this API call. It's hardly useful.
    async fn APIs(&self) -> Result<Vec<madmin::KMSAPI>>;

    // Stat returns the current KMS status.
    async fn Status(&self) -> Result<HashMap<String, madmin::ItemState>>;

    // CreateKey creates a new key at the KMS with the given key ID.
    async fn CreateKey(&self, req: &CreateKeyRequest) -> Result<()>;

    async fn ListKeys(&self, req: &ListRequest) -> Result<(Vec<madmin::KMSKeyInfo>, String)>;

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
    async fn GenerateKey(&self, req: &GenerateKeyRequest) -> Result<DEK>;

    // DecryptKey decrypts the ciphertext with the key referenced
    // by the key ID. The context must match the context value
    // used to generate the ciphertext.
    async fn Decrypt(&self, req: &DecryptRequest) -> Result<Vec<u8>>;

    // MAC generates the checksum of the given req.Message using the key
    // with the req.Name at the KMS.
    async fn MAC(&self, req: &MACRequest) -> Result<Vec<u8>>;
}

// compiler checks
// var ( _ conn = (*kmsConn)(nil); _ conn = (*kesConn)(nil); _ conn = secretKey{} )
const _: () = {
    fn _assert_conn<T: conn>() {}
    fn _checks() {
        _assert_conn::<kmsConn>();
        _assert_conn::<kesConn>();
        _assert_conn::<secretKey>();
    }
};

// Supported KMS types
pub const MinKMS: Type = Type(1); // s3.lite KMS
pub const MinKES: Type = Type(2); // s3.lite MinKES
pub const Builtin: Type = Type(3); // Builtin single key KMS implementation

// Type identifies the KMS type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Type(pub u32);

impl Type {
    // String returns the Type's string representation
    pub fn String(&self) -> String {
        match *self {
            MinKMS => "s3.lite KMS".to_string(),
            MinKES => "s3.lite KES".to_string(),
            Builtin => "s3.lite builtin".to_string(),
            _ => format!("!INVALID:{}", self.0 as i64),
        }
    }
}

impl std::fmt::Display for Type {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.String())
    }
}

// Status describes the current state of a KMS.
#[derive(Debug, Clone, Default)]
pub struct Status {
    pub Online: HashMap<String, ()>,
    pub Offline: HashMap<String, Error>,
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
    pub KeyID: String,      // Name of the master key
    pub Version: i64,       // Version of the master key (MinKMS only)
    pub Plaintext: Vec<u8>, // Paintext of the data encryption key
    pub Ciphertext: Vec<u8>, // Ciphertext of the data encryption key
}

// var ( _ encoding.TextMarshaler = (*DEK)(nil); _ encoding.TextUnmarshaler = (*DEK)(nil) )

mod b64bytes {
    use base64::Engine;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &Vec<u8>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&base64::engine::general_purpose::STANDARD.encode(v))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let o: Option<String> = Option::deserialize(d)?;
        match o {
            None => Ok(Vec::new()),
            Some(s) => base64::engine::general_purpose::STANDARD
                .decode(s)
                .map_err(serde::de::Error::custom),
        }
    }
}

impl DEK {
    // MarshalText encodes the DEK's key ID and ciphertext
    // as JSON.
    pub fn MarshalText(&self) -> Result<Vec<u8>> {
        #[derive(Serialize)]
        struct JSON {
            #[serde(rename = "keyid")]
            KeyID: String,
            #[serde(rename = "version", skip_serializing_if = "is_zero_u32")]
            Version: u32,
            #[serde(rename = "ciphertext", serialize_with = "b64bytes::serialize")]
            Ciphertext: Vec<u8>,
        }
        fn is_zero_u32(v: &u32) -> bool {
            *v == 0
        }
        Ok(serde_json::to_vec(&JSON {
            KeyID: self.KeyID.clone(),
            Version: self.Version as u32,
            Ciphertext: self.Ciphertext.clone(),
        })?)
    }

    // UnmarshalText tries to decode text as JSON representation
    // of a DEK and sets DEK's key ID and ciphertext to the
    // decoded values.
    //
    // It sets DEK's plaintext to nil.
    pub fn UnmarshalText(&mut self, text: &[u8]) -> Result<()> {
        #[derive(Deserialize, Default)]
        struct JSON {
            #[serde(rename = "keyid", default)]
            KeyID: String,
            #[serde(rename = "version", default)]
            Version: u32,
            #[serde(rename = "ciphertext", default, deserialize_with = "b64bytes::deserialize")]
            Ciphertext: Vec<u8>,
        }
        let v: JSON = serde_json::from_slice(text)?;
        self.KeyID = v.KeyID;
        self.Version = v.Version as i64;
        self.Plaintext = Vec::new();
        self.Ciphertext = v.Ciphertext;
        Ok(())
    }
}

use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::collections::VecDeque;
use std::io::{Read, Write};
use tokio::io::{AsyncRead, AsyncWrite};
use crate::adapters::{Core, DareReader, DareWriter};
use crate::format::{
    AEAD, Cipher, Config, DecCore, ERR_INVALID_KEY_SIZE, EncCore, NOT_AUTHENTIC, SioError,
    TAG_SIZE, io_err,
};
use crate::api::stream::Stream;

// ---------------------------------------------------------------------------------------------
// secure-io/sio-go subset: Algorithm / Stream (STREAM construction, used for KMS-managed config encryption)
//
// Layout verified against secure-io/sio-go v0.3.1 (sio.go / reader.go): AEAD nonce = nonce(8) || seqnum(4, little
// endian); seqnum 0 is spent on the associated-data tag `tag = AEAD.Seal(nil, nonce||0, nil, associatedData)`, data
// fragments are numbered from 1; every fragment is sealed with AD = flag || tag where flag is 0x00, or 0x80 for the
// final fragment; fragments hold 16 KiB (a full final fragment is possible: end of input is found by look-ahead).

/// Algorithm is a supported STREAM AEAD.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Algorithm {
    Aes256Gcm,
    ChaCha20Poly1305,
}

impl Algorithm {
pub(super) fn name(&self) -> &'static str {
        match self {
            Algorithm::Aes256Gcm => "AES-256-GCM",
            Algorithm::ChaCha20Poly1305 => "ChaCha20Poly1305",
        }
    }

/// Stream returns a new Stream using the given 256 bit key.
    pub fn stream(&self, key: &[u8]) -> Result<Stream> {
        let key = <[u8; 32]>::try_from(key).map_err(|_| anyhow::Error::new(ERR_INVALID_KEY_SIZE))?;
        let cipher = match self {
            Algorithm::Aes256Gcm => Cipher::AesGcm,
            Algorithm::ChaCha20Poly1305 => Cipher::ChaCha20Poly1305,
        };
        Ok(Stream { aead: Arc::new(AEAD::new(cipher, &key)) })
    }
}

impl Serialize for Algorithm {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for Algorithm {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        match text.as_str() {
            "AES-256-GCM" | "AES_256_GCM" => Ok(Algorithm::Aes256Gcm),
            "ChaCha20Poly1305" | "CHACHA20_POLY1305" | "ChaCha20-Poly1305" => Ok(Algorithm::ChaCha20Poly1305),
            other => Err(serde::de::Error::custom(format!("sio: unknown algorithm '{other}'"))),
        }
    }
}

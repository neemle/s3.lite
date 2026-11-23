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
use crate::api::algorithm::Algorithm;

pub const AES_256_GCM: Algorithm = Algorithm::Aes256Gcm;

pub const CHA_CHA20_POLY1305: Algorithm = Algorithm::ChaCha20Poly1305;

/// DefaultBufSize is the default plaintext chunk size of a Stream.
pub const DEFAULT_BUF_SIZE: usize = 1 << 14;

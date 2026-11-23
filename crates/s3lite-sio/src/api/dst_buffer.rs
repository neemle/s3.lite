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

/// Destination buffer of DecryptBuffer (Go: `dst []byte`, nil allowed).
pub trait DstBuffer {
    fn into_dst(self) -> Vec<u8>;
}

impl DstBuffer for Vec<u8> {
    fn into_dst(self) -> Vec<u8> {
        self
    }
}

impl DstBuffer for Option<Vec<u8>> {
    fn into_dst(self) -> Vec<u8> {
        self.unwrap_or_default()
    }
}

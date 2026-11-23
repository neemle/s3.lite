use crate::domain::kernel::bpool;
use std::sync::LazyLock;
use anyhow::{anyhow, bail};
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::time::SystemTime;
use base64::Engine;
use crate::jwt::parser::crypto_hash::CryptoHash;

// SigningMethodHMAC - Implements the HMAC-SHA family of signing methods signing methods
// Expects key type of []byte for both signing and validation
pub struct SigningMethodHMAC {
    pub name: String,
    pub(crate) hash: CryptoHash,
}

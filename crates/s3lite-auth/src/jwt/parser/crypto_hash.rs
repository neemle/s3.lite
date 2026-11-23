use crate::domain::kernel::bpool;
use std::sync::LazyLock;
use anyhow::{anyhow, bail};
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::time::SystemTime;
use base64::Engine;

// TODO(port): crypto.Hash stand-in
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CryptoHash {
    SHA256,
    SHA384,
    SHA512,
}

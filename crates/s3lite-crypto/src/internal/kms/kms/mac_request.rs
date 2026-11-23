use crate::internal::kms::conn::{Conn, DEK, Type};
use crate::internal::kms::context::Context;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use crate::internal::kms::Error;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::LazyLock;
use crate::internal::admin_types;

// MACRequest is a structure containing fields
// and options for generating message authentication
// codes (MAC).
#[derive(Debug, Clone, Default)]
pub struct MACRequest {
    // Name is the name of the master key used decrypt
    // the ciphertext.
    pub name: String,

    pub version: i64,

    pub message: Vec<u8>,
}

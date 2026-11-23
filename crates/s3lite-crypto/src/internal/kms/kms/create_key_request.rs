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

// CreateKeyRequest is a structure containing fields
// and options for creating keys.
#[derive(Debug, Clone, Default)]
pub struct CreateKeyRequest {
    // Name is the name of the key that gets created.
    pub name: String,
}

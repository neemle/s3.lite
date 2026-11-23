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

// GenerateKeyRequest is a structure containing fields
// and options for generating data keys.
#[derive(Debug, Clone, Default)]
pub struct GenerateKeyRequest {
    // Name is the name of the master key used to generate
    // the data key.
    pub name: String,

    // AssociatedData is optional data that is cryptographically
    // associated with the generated data key. The same data
    // must be provided when decrypting an encrypted data key.
    //
    // Typically, associated data is some metadata about the
    // data key. For example, the name of the object for which
    // the data key is used.
    pub associated_data: Context,
}

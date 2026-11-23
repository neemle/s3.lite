use base64::Engine as _;
use crate::internal::headers as xhttp;
use crate::prelude::{Error, Result};
use sha2::digest::{DynDigest, InvalidBufferSize};
use tokio_util::sync::CancellationToken;
use crate::internal::hash::sha256;
use crate::internal::hash::errors::ChecksumMismatch;
use anyhow::anyhow;
use std::collections::HashMap;
use crate::internal::hash::crc::CRC64_TABLE;
use crate::internal::hash::reader::ERR_INVALID_CHECKSUM;

/// Sink for internal errors of this crate (Go `logger.LogIf(ctx, "hash", err)`). The logger sits at the same
/// rank, so the root installs it with [`SetLogIfHook`] during start-up.
pub(crate) type LogIfFn = fn(Error);

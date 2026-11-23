use s3lite_urlkit::Values as url_Values;
use s3lite_urlkit::s3_escape as url_QueryEscape;
use parking_lot::Mutex as PMutex;
use s3lite_types::cmd::byte_pool::{MAX_BUFFER_SIZE, get_byte_buffer, get_byte_buffer_cap, put_byte_buffer};
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use crate::internal::bpool;
use crate::internal::grid::handlers::RoundTripper;

// tinylib/msgp helpers -> `rmp` crate (see msgp_* helpers at the bottom of this file)

// Recycler will override the internal reuse in typed handlers.
// When this is supported, the handler will not do internal pooling of objects,
// call Recycle() when the object is no longer needed.
// The recycler should handle nil pointers.
pub trait Recycler {
    fn recycle(&mut self);
}

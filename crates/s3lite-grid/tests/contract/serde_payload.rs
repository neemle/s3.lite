use s3lite_grid::internal::grid::*;
use s3lite_ctx::Ctx;
use s3lite_testkit::catch_panic;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// payload types of a service crate, registered with the exported macros (the orphan rule lets a crate implement the
// grid's `RoundTripper` for its own types)
// ---------------------------------------------------------------------------

/// A type without a msgp codec yet: rmp-serde named maps.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct SerdePayload {
    pub(super) name: String,
    pub(super) n: u32,
}

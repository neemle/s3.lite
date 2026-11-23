//! OpenID Connect: discovery, JWKS retrieval, role ARNs, provider listing, settings and claim helpers, against an
//! in-process provider (`idp.rs`).

mod lookup_are;
mod sts_duration;

use lookup_are::{claim_cfg, lookup};

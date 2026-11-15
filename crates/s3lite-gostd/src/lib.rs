//! s3lite-gostd: Go-stdlib / SDK mimic layer (frozen shim API consumed by ported code); rank R0, interim shim crate.
//!
//! # What lives here
//! `vendor::*` (about 250 modules: Go `net/http`, `io`, `json`, `time`, `sync`, `context`, `x509`, `crypto/tls`
//! data model, `msgp`, `s2`, Azure/GCS/OIDC clients, ...) plus `domain::kernel::{gotime, goduration, time}`.
//! The module tree mirrors the root crate (`crate::vendor::*`, `crate::domain::kernel::*`, `crate::prelude`), so the
//! moved files keep their `crate::...` paths; the root crate re-exports this tree as a facade
//! (`pub use s3lite_gostd::vendor::*`, `domain::kernel::{gotime, goduration, time}`), so old paths keep resolving.
//! Not in this crate: the console family and `participle` / `simdjson` / `parquetgo` (they go with the console and
//! `s3lite-s3select`), and the root facade modules that carry impls tied to root types (`vendor::{crypto_tls, jwtgo,
//! zip}`: certificate manager, JWKS key verification, admin profile `FileInfo`).
//!
//! # Contract
//! The public surface is the frozen shim API ported code was written against (Go names, `anyhow` errors). It does not
//! change except to remove items. Crates that only need the small shims depend on it with `default-features = false`:
//! the heavy client stacks sit behind features (`cloud`, `ssh`, `ftp`, `httptest`, `zstd`, `reedsolomon`), and
//! `default = ["full"]` keeps the root's behaviour unchanged.
//!
//! # Shrinking plan (coverage class C, outside the 100% gate; arch/coverage/exempt.toml)
//! * No new consumers: new code uses the Rust ecosystem directly (`std::io`, `tokio`, `http`, `chrono`, ...).
//! * Each shim is deleted by rewriting its call sites to Rust idioms (arch/modules.toml `shim-*` groups list the
//!   targets); the feature-gated client modules are the first candidates, then `s3lite-gostd-net` for `net_http`
//!   and friends. When a shim loses its last consumer it is removed here together with its tests.
//! * Back references to the application are forbidden: items the shims need from application types live next to
//!   the type (see the root facade modules above) and are bound through traits owned by this crate.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub mod prelude;
pub mod vendor;
pub mod domain {
    pub mod kernel {
        pub mod goduration;
        pub mod gotime;
        pub mod time;
    }
}

//! s3lite-state (rank R5): the building blocks of the process state of the server, kept below the engine crates so that
//! every layer can name them.
//!
//! The server used to keep its state in about 220 module-level `static`s (the Go `globalXxx` variables). Step A of the
//! AppState migration (spec "AppState design") groups them into per-context structs of one `AppState` in
//! `s3lite-services`, built once by the composition root and handed down. This crate holds what those structs are made of:
//!
//! * [`Svc`]: the nilable service slot (Go `var globalX *X`). Safe (no `unsafe`), lock-free to read, replaceable; a read
//!   of an empty slot is a typed [`NotInitialized`] error ([`Svc::svc_get`]) or, through `Deref`, a panic whose payload is
//!   that error (never a bare string), which the request recovery layer answers as 503 `ServerNotInitialized`.
//! * [`AtomicPointer`]: Go `atomic.Pointer[T]`.
//! * [`state_struct!`]: declares one context struct whose fields carry the initial value of the static they replace;
//!   `new()` is `const`, so a state can also live in a `static` (a test or a bench) at a constant address.
//!
//! # Contract tier
//! Tier 2, internal Rust contract. No wire format is touched. The crate holds no process-wide state of its own and
//! spawns nothing.
mod error;
mod macros;
mod pointer;
mod svc;

pub use error::NotInitialized;
pub use pointer::AtomicPointer;
pub use svc::{Svc, SvcWrite};

#[cfg(test)]
mod contract_tests;

//! s3lite-ctx: the cancellation context passed through every long-running operation of the server.
//!
//! A [`Ctx`] is a [`tokio_util::sync::CancellationToken`] plus an optional deadline, the cause of the cancellation
//! and typed values, behind an `Arc`: cloning is cheap and all clones observe the same state.
//!
//! * [`Ctx::child`], [`Ctx::with_timeout`] and [`Ctx::with_deadline`] derive a context that ends when its parent ends
//!   or when it is cancelled itself; cancelling a child never touches the parent.
//! * [`Ctx::cancelled`] is the future to `select!` on, [`Ctx::err`] tells why a context ended and
//!   [`Ctx::cause`] carries the error the canceller supplied.
//! * [`Ctx::with_value`] / [`Ctx::value`] carry request-scoped data keyed by its type; wrap values of common types
//!   (`bool`, `String`, ...) in a newtype so unrelated users cannot collide.
//! * [`is_canceled`] / [`is_deadline_exceeded`] classify errors that went through `anyhow`.
//!
//! Rank R0: the crate depends on no other s3lite crate.

mod ctx;
mod error;
mod node;
mod timer;

pub use ctx::Ctx;
pub use error::{is_canceled, is_deadline_exceeded, CtxError};
pub use tokio::time::Instant;
pub use tokio_util::sync::{CancellationToken, WaitForCancellationFutureOwned};

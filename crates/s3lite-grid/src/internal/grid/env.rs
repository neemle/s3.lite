//! Process-wide knobs of the grid transport (`GridEnv`, hook seam of the W4 grid extraction).
//!
//! The grid reads no global of the server (deployment id, local node name, TLS roots, auth tokens and the like are all
//! passed in through `ManagerOptions` / `ConnectWS`). What it does own are two Go package-level function variables,
//! `grid.GetByteBuffer` / `grid.PutByteBuffer` ("can be replaced with a function that returns a small byte buffer"),
//! and the deadline of a single request that carries none. They live here behind one trait so that the composition root
//! (or a test) can replace them once, without statics in the transport itself.
//!
//! Without an installed environment [`env`] answers with the defaults below, which are exactly what the transport did
//! before the hook existed: a pool of 4 KiB buffers (and one of 32 KiB buffers for larger sizes) and a 60 second
//! deadline. The environment is installed at most once ([`set_env`] keeps the first one); installing is cheap and
//! thread-safe, reading it never blocks.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use once_cell::sync::OnceCell;

/// What the transport asks of its host process. Every method has a default (the pre-hook behaviour).
pub trait GridEnv: Send + Sync + 'static {
    /// A length 0 byte buffer (any capacity). Replaces `grid.GetByteBuffer`. `PutByteBuffer` returns it.
    fn get_byte_buffer(&self) -> Vec<u8> {
        let mut b = internalByteBuffer.Get();
        b.clear();
        b
    }

    /// Takes a buffer back. Buffers smaller than [`minBufferSize`] or at least [`maxBufferSize`] are dropped.
    fn put_byte_buffer(&self, b: Vec<u8>) {
        if b.capacity() >= biggerBufMin && b.capacity() < biggerBufMax {
            internal32KByteBuffer.Put(b);
            return;
        }
        if b.capacity() >= minBufferSize && b.capacity() < biggerBufMin {
            internalByteBuffer.Put(b);
            return;
        }
    }

    /// Deadline of a single (non streaming) request whose context has none: [`defaultSingleRequestTimeout`] (60 s).
    fn single_request_timeout(&self) -> Duration {
        defaultSingleRequestTimeout
    }
}

struct DefaultGridEnv;
impl GridEnv for DefaultGridEnv {}

static GRID_ENV: OnceCell<&'static dyn GridEnv> = OnceCell::new();
static DEFAULT_ENV: DefaultGridEnv = DefaultGridEnv;

/// Installs the environment of the grid; returns false (and keeps the first one) when one is already installed.
pub fn set_env(env: &'static dyn GridEnv) -> bool {
    GRID_ENV.set(env).is_ok()
}

/// The installed environment, or the defaults.
pub fn env() -> &'static dyn GridEnv {
    match GRID_ENV.get() {
        Some(e) => *e,
        None => &DEFAULT_ENV,
    }
}

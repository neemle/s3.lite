//! Go package `internal/ringbuffer`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod ring_buffer;
pub use ring_buffer::*;

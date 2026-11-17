//! The legacy `net/http` bridge of the server (`s3lite-services::internal::http`): a shim `Handler` served through
//! `UseHandler`, the channel-backed response writer (back-pressure, panics, upgrades) and the response recorder. In-process,
//! 127.0.0.1, ephemeral ports. The neutral server (`UseFallback`) is tested in `s3lite-http`.
#![allow(non_snake_case, non_upper_case_globals, dead_code)]

mod backpressure;
mod bridge;
mod common;
mod panics;
mod recorders;

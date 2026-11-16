//! First-start bootstrap from environment variables (DOS-81): the pure spec parser (`spec`), the idempotent applier over
//! the narrow `BootstrapPorts` trait (`apply`) and the server-facing half that implements those ports over the object
//! layer, IAM and the namespace lock (`server`). Rust-only feature, not a Go stem; it lives with the application layer
//! because it drives the services, the composition root only calls `server::run_server_bootstrap`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub mod apply;
pub mod server;
pub mod spec;

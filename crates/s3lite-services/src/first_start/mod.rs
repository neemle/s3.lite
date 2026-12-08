//! First-start bootstrap from environment variables (DOS-81): the pure spec parser (`spec`), the idempotent applier over
//! the narrow `BootstrapPorts` trait (`apply`) and the server-facing half that implements those ports over the object
//! layer, IAM and the namespace lock (`server`). Rust-only feature, not a reference stem; it lives with the application
//! layer because it drives the services, the composition root only calls `server::run_server_bootstrap`.
#![warn(unused_must_use)]

pub mod apply;
pub mod server;
pub mod spec;

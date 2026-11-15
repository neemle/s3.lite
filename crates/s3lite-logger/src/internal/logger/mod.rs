//! Go package `internal/logger`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub mod message;
pub mod target;
mod audit;
pub use audit::*;
mod console;
pub use console::*;
mod hooks;
pub use hooks::*;
mod logger;
pub use logger::*;
mod logonce;
pub use logonce::*;
mod logrotate;
pub use logrotate::*;
mod reqinfo;
pub use reqinfo::*;
mod subsys;
pub use subsys::*;
mod targets;
pub use targets::*;
mod utils;
pub use utils::*;

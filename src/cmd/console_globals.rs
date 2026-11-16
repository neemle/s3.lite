//! The console server handle: the console is an inbound adapter (crate `s3lite-console`), so its global lives with the root.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;

pub static globalConsoleSrv: Svc<crate::vendor::console::api::Server> = Svc::new();

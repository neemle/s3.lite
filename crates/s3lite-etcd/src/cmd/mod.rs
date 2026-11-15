//! Go package `cmd`, the etcd stem and the four items it needs from the other stems of the package
//! (`defaultContextTimeout`, `etcdLogIf`/`etcdLogOnceIf`, `ConfigError::NotFound`, `options`). The root `cmd` re-exports
//! them from here so every old path keeps resolving.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

mod etcd;
pub use etcd::*;
mod support;
pub use support::*;

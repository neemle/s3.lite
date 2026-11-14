//! Go package `internal/dsync`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

mod drwmutex;
pub use drwmutex::*;
mod dsync;
pub use dsync::*;
mod lock_args;
pub use lock_args::*;
#[cfg(any())] // msgp-generated serializer: replace with serde/rmp derive on the types
mod lock_args_gen;
#[cfg(any())] // msgp-generated serializer: replace with serde/rmp derive on the types
pub use lock_args_gen::*;
mod locked_rand;
pub use locked_rand::*;
mod locker;
pub use locker::*;
mod utils;
pub use utils::*;

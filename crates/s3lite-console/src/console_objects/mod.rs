//! `ConsoleBackend` and `ServerApi` implemented over the object-layer port and the server's own listener. The
//! `IamBackend` implementation over the IAM system stays in the root crate (`vendor::console_objects::iam*`): it
//! reads the process-wide IAM state, which a library crate cannot own.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub mod backend;
pub mod buckets;
pub mod info;
pub mod layer;
pub mod loopback;
pub mod objects;

pub use backend::{CredsFn, ObjectLayerBackend, ObjectLayerFn};
pub use loopback::{Listener, ListenerFn, Loopback};

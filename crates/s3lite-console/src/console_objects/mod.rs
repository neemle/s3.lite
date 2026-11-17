//! `ConsoleBackend` and `ServerApi` implemented over the object-layer port and the server's own listener. The
//! `IamBackend` implementation over the IAM system stays in the root crate (`adapters::console_iam::iam*`): it
//! reads the process-wide IAM state, which a library crate cannot own.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

pub mod backend;
pub mod buckets;
pub mod info;
pub mod layer;
pub mod loopback;
pub mod objects;

pub use backend::{CredsFn, ObjectLayerBackend, ObjectLayerFn};
pub use loopback::{Listener, ListenerFn, Loopback};

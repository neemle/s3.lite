//! vendor shim `console_objects` -- implements the console's `ConsoleBackend` port over `ports::object::ObjectLayer`.
//! It lives with the console shims because the ObjectLayer port is still expressed in Go-stdlib shims
//! (`vendor::context`, `vendor::io`, `vendor::net_http`) and `cmd` datatypes; the console adapter itself
//! (`crate::console`) stays free of them. Moves into the console adapter crate with the ports clean-up.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub mod backend;
pub mod buckets;
pub mod iam;
pub mod iam_authz;
pub mod iam_groups;
pub mod iam_policies;
pub mod iam_svc;
pub mod iam_users;
pub mod info;
pub mod layer;
pub mod loopback;
pub mod objects;

pub use backend::{CredsFn, ObjectLayerBackend, ObjectLayerFn};
pub use iam::IamSysBackend;
pub use loopback::{Listener, ListenerFn, Loopback};

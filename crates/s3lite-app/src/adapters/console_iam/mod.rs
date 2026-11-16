//! vendor shim `console_objects`: the object-layer adapters of the console live in `s3lite-console`
//! (`s3lite_console::console_objects`, re-exported here); the `IamBackend` implementation over `globalIAMSys` stays in the
//! root crate because it reads the process-wide IAM state.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub mod iam;
pub mod iam_authz;
pub mod iam_groups;
pub mod iam_policies;
pub mod iam_svc;
pub mod iam_users;

pub use iam::IamSysBackend;
pub use s3lite_console::console_objects::*;

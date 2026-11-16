//! Facade: the `internal` namespace lives in the crate `s3lite-services` (W5); the old paths keep resolving.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
pub use s3lite_services::internal::*;

//! Domain layer (Z0): pure vocabulary and rule engines. Old module paths are kept alive by
//! re-export seams (`pub use crate::domain::...` at the former location).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub use s3lite_kernel::domain::kernel;
pub use s3lite_policy::domain::policy;
pub use s3lite_bucket_rules::domain::bucket_rules;
pub use s3lite_auth as auth;
pub mod types;

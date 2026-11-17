//! Layered `domain` namespace of the crate: the root crate re-exports every module with `pub use s3lite_types::domain::..`.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
pub mod types;
// Lower-crate modules the moved files name through `crate::domain::kernel::..` (private seam, not part of the API).
pub(crate) use s3lite_kernel::domain::kernel;

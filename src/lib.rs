#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
pub mod prelude;
// Go-io adapter macros live in the gostd crate; the old `crate::impl_io_*!` paths keep working.
pub use s3lite_gostd::{impl_io_Reader_async, impl_io_Reader_std, impl_io_Writer_std};
// Grid payload-codec macros live in the grid crate; the old `crate::impl_RoundTripper_*!` paths keep working.
pub use s3lite_grid::{impl_RoundTripper_inherent, impl_RoundTripper_msgp, impl_RoundTripper_serde};
pub mod cmd;
pub mod internal;
pub mod vendor;
pub mod pkg;
pub use s3lite_madmin as madmin;
pub use s3lite_s3client as s3_client;
pub use s3lite_sio as sio;
pub use s3lite_crypto::kms_go;
pub mod ports;
pub mod domain;
pub mod bootstrap;
pub mod console;

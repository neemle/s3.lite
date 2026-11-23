//! The `S3` trait of s3s over the object layer: one line per operation, the rest answers NotImplemented
//! (the default of the trait).

mod adapter;
mod adapter_s3;

pub(crate) use adapter::Adapter;

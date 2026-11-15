//! Context ports. The cross-context traits (Authorizer, BucketConfigView, ...) do not exist yet (introduced in M1.10);
//! for now this re-exports the shared request context `Ctx` (crate s3lite-ctx).
pub use s3lite_ctx::Ctx;

//! Shared imports for every ported file. Add liberally.
pub use std::collections::HashMap;
pub use std::sync::Arc;
pub use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
pub type Error = anyhow::Error;
pub type Result<T> = std::result::Result<T, Error>;
// Go `time.Time` methods (IsZero, After, UTC, Format, ...) on `s3lite_time::Timestamp`.
// crypto::Type (SSEC / S3 / S3KMS: IsRequested, IsEncrypted, String) trait methods in scope everywhere.
pub use crate::internal::crypto::Type as _;
// base64 engine encode/decode methods in scope everywhere.
// internal/store Store trait (Open / Put / Get / Del ...) methods in scope everywhere.
// logger::GetReqInfo(ctx).SetTags(..) / AppendTags(..) on the Option<Arc<ReqInfo>> pointer.
// hash::Reader nil-pointer method forwards (Option<Arc<Reader>>.Size() / .ActualSize()).
// Go `time.Duration` methods (Seconds, Milliseconds, ...) on std/chrono durations.

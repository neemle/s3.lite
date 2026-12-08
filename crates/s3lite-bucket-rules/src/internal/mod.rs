//! The reference package `internal` (the bucket-rules subset).
pub mod bucket;
pub mod event;
pub use s3lite_kernel::domain::kernel::{amztime, pubsub};
pub use s3lite_kernel::internal::ioutil;
pub use s3lite_http::internal::http;
pub use s3lite_logger::internal::logger;
pub use s3lite_crypto::internal::crypto;
pub use s3lite_admin_types as admin_types;

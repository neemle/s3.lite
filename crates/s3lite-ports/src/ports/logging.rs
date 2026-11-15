//! Log-sink port. Replaces Go `logger.Target` (internal/logger/targets.go). The trait is owned by crate
//! `s3lite-logger` (the registry that dispatches to it lives there); this module keeps the old path.
pub use s3lite_logger::internal::logger::LogSink;

//! PORT OF go-src/cmd/bucket-lifecycle-incomplete.go (174 lines)
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use std::sync::atomic::AtomicI64;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_service_core::internal::event;












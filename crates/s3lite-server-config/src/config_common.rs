//! PORT OF go-src/cmd/config-common.go (97 lines)
#![warn(unused_must_use)]
use s3lite_types::reloc::readers::GetObjectReader;
use s3lite_service_core::cmd::ObjectDeleter;
use s3lite_service_core::cmd::ObjectIO;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::reloc::readers::PutObjReader;
use s3lite_ports::ports::object::ReadRequest;
use anyhow::Result;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_hash::internal::hash;
use s3lite_ctx::Ctx;

// ConfigError::NotFound lives in crate s3lite-etcd (re-exported by cmd::etcd).










// Note: Arc<dyn ObjectLayer> / &dyn ObjectLayer are covered by the blanket objectIO / objectDeleter impls above.

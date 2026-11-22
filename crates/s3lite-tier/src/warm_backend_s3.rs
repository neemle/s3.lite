//! PORT OF go-src/cmd/warm-backend-s3.go (182 lines)
#![warn(unused_must_use)]
use s3lite_ports::cmd::RemoteVersionID;
use anyhow::Result;
use s3lite_kernel::domain::kernel::objnames::SLASH_PATH_SEPARATOR;
use s3lite_ports::cmd::WarmBackendGetOpts;
use s3lite_service_core::cmd::WarmBackendS3;
use s3lite_xl_storage::cmd::remove_entries;
use async_trait::async_trait;
use std::collections::HashMap;
use s3lite_admin_types as admin_types;
use s3lite_s3client as s3_client;
use s3lite_s3client::pkg::credentials;







#[cfg(test)]
pub mod tests;

//! PORT OF go-src/cmd/warm-backend-azure.go (249 lines), on the `object_store` crate (see `warm_backend_objstore`).
#![warn(unused_must_use)]
use s3lite_types::cmd::InvalidRange;
use s3lite_ports::cmd::RemoteVersionID;
use anyhow::Result;
use s3lite_service_core::cmd::WarmBackendAzure;
use s3lite_ports::cmd::WarmBackendGetOpts;
use s3lite_xl_storage::cmd::remove_entries;
use s3lite_admin_types as admin_types;
use async_trait::async_trait;
use object_store::azure::MicrosoftAzureBuilder;
use std::collections::HashMap;
use std::sync::Arc;









#[cfg(test)]
pub mod tests;

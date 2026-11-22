//! PORT OF go-src/cmd/admin-server-info.go (171 lines)
#![warn(unused_must_use)]
use s3lite_admin_types as admin_types;
use crate::internal::config;
use s3lite_crypto::internal::kms;
use s3lite_kernel::pkg::envname;
use s3lite_kernel::domain::kernel::net as xnet;







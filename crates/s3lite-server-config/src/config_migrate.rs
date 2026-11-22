//! PORT OF go-src/cmd/config-migrate.go (193 lines)
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use std::sync::atomic::Ordering;
use s3lite_service_core::internal::config;
use s3lite_config::internal::config::compress;
use s3lite_idp::internal::config::identity::ldap as xldap;
use s3lite_idp::internal::config::identity::openid;
use s3lite_notify::internal::config::notify;
use s3lite_idp::internal::config::policy::opa;
use s3lite_config::internal::config::storageclass;
use s3lite_notify::internal::event::target;
use s3lite_service_core::internal::logger;
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_config::pkg::quick;
use s3lite_kernel::domain::kernel::pathx;












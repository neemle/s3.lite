//! PORT OF go-src/cmd/config-versions.go (79 lines)
#![warn(unused_must_use)]
use s3lite_auth::auth;
use s3lite_service_core::internal::config;
use s3lite_config::internal::config::compress;
use s3lite_idp::internal::config::identity::ldap as xldap;
use s3lite_idp::internal::config::identity::openid;
use s3lite_notify::internal::config::notify;
use s3lite_idp::internal::config::policy::opa;
use s3lite_config::internal::config::storageclass;
use s3lite_service_core::internal::logger;



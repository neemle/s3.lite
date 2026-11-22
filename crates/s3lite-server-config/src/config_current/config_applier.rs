//! ConfigApplier: the single writer of the reloadable configuration groups (AppState design: `applyDynamicConfig`).
//!
//! Every function that used to write the global config statics (and the worker/scanner/ILM knobs a reload also turns) now lives on
//! [`ConfigApplier`], which holds the state it writes. The process uses [`ConfigApplier::global`]; a test builds its own
//! `AppState`, applies a configuration and asserts that only that state changed.
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use std::sync::atomic::Ordering;
use s3lite_service_core::internal::config;
use s3lite_config::internal::config::api;
use s3lite_config::internal::config::batch;
use s3lite_config::internal::config::compress;
use s3lite_etcd::internal::config::dns;
use s3lite_config::internal::config::drive;
use s3lite_etcd::internal::config::etcd;
use s3lite_config::internal::config::heal;
use s3lite_config::internal::config::ilm;
use s3lite_notify::internal::config::notify;
use s3lite_config::internal::config::scanner;
use s3lite_config::internal::config::storageclass;
use s3lite_crypto::internal::crypto;
use s3lite_service_core::internal::logger;
use s3lite_kernel::pkg::env;








#[cfg(test)]
#[path = "config_applier_tests.rs"]
mod config_applier_tests;

//! Items lowered out of `cmd/config_current/part_03_apply_dynamic_config_for_sub_sys` so that the crates form a DAG (services split, phase A).

use std::sync::Arc;
use crate::cmd::Error;
use crate::cmd::config_log_once_console_if;
use crate::cmd::config_log_once_if;
use s3lite_ctx::Ctx;
use s3lite_admin_types;
use crate::internal::config;

// configLogOnceConsoleFn adapts configLogOnceConsoleIf to the logger targets' LogOnce callback.
pub fn config_log_once_console_fn() -> Arc<dyn Fn(tokio_util::sync::CancellationToken, &Error, &str) + Send + Sync> {
    Arc::new(|ctx: tokio_util::sync::CancellationToken, err: &Error, id: &str| {
        config_log_once_console_if(&Ctx::from(ctx), err, id, &[]);
    })
}

// configLogOnceFn adapts configLogOnceIf to the logger targets' LogOnce callback.
pub fn config_log_once_fn() -> Arc<dyn Fn(tokio_util::sync::CancellationToken, &Error, &str) + Send + Sync> {
    Arc::new(|ctx: tokio_util::sync::CancellationToken, err: &Error, id: &str| {
        config_log_once_if(&Ctx::from(ctx), err, id, &[]);
    })
}

pub fn new_server_config() -> config::Config {
    config::new()
}

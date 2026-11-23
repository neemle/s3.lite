use crate::cmd::*;
use s3lite_api::prelude::*;
use parking_lot::Mutex as PLMutex;
use s3lite_api::internal::http as xhttp;
use s3lite_api::s3_client as s3c;
use s3lite_api::internal::{auth, color, config, logger};
use s3lite_api::internal::config::api;
use s3lite_api::pkg::{certs, env};
use s3lite_api::s3_client::pkg::credentials;
use s3lite_ctx::Ctx;
use s3lite_rt::supervisor::spawn_supervised;
use s3lite_services::first_start::spec::BootstrapSpec;
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::sync::atomic::Ordering;
use crate::cmd::boot::boot_warnings::BootWarnings;
use crate::cmd::boot::boot_init::in_order;
use crate::cmd::boot::init_bucket::init_server_client;
use crate::cmd::boot::object_boot::ObjectBoot;

/// The booted server before the object layer exists (S1-S14); [`AppRunner::run`] performs S15-S21.
pub(crate) struct AppRunner {
    pub(super) app: App,
    pub(super) warnings: BootWarnings,
    pub(super) env_bootstrap: Option<BootstrapSpec>,
}

impl AppRunner {
/// Stages S15-S21; returns when the services are initialising in the background.
    pub(crate) async fn run(self) -> BootResult<()> {
        let boot = ObjectBoot {
            app: self.app,
            warnings: self.warnings,
            env_bootstrap: RefCell::new(self.env_bootstrap),
            object: RefCell::new(None),
            config_error: RefCell::new(None),
        };
        in_order(vec![
            Box::pin(boot.create_object_layer()),
            Box::pin(boot.load_configuration()),
            Box::pin(init_server_client(boot.app)),
            Box::pin(boot.start_background_services()),
            Box::pin(boot.start_metrics()),
        ])
        .await
    }
}

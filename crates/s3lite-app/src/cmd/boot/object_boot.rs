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
use crate::cmd::boot::obj::Obj;
use crate::cmd::boot::boot_warnings::BootWarnings;
use crate::cmd::boot::config_init::{init_server_config, new_object_layer, set_node_names_hex, spawn_background_init, spawn_iam, wait_for_quorum, warn_default_credentials};

/// What the stages after the object layer share.
pub(super) struct ObjectBoot {
    pub(super) app: App,
    pub(super) warnings: BootWarnings,
    pub(super) env_bootstrap: RefCell<Option<BootstrapSpec>>,
    pub(super) object: RefCell<Option<Obj>>,
    pub(super) config_error: RefCell<Option<Error>>,
}

impl ObjectBoot {
/// The object layer of the server; the stages that need it run after the stage that creates it.
    pub(super) fn object(&self) -> Obj {
        match self.object.borrow().clone() {
            Some(object) => object,
            None => panic!("a boot stage needs the object layer before the stage that creates it has run"),
        }
    }

/// S15-S16: the object layer, the hashed node names.
    pub(super) async fn create_object_layer(&self) -> BootResult<()> {
        let created = new_object_layer(self.app).await?;
        *self.object.borrow_mut() = Some(created);
        set_node_names_hex(self.app);
        Ok(())
    }

/// S17-S18: the read quorum, the server configuration (a retriable failure is kept for the startup message).
    pub(super) async fn load_configuration(&self) -> BootResult<()> {
        wait_for_quorum(self.app, &self.object()).await;
        init_server_config(self.app, &self.object()).await.map(|error| *self.config_error.borrow_mut() = error)
    }

/// S19-S20: users and policies, and the background services, in the background.
    pub(super) async fn start_background_services(&self) -> BootResult<()> {
        warn_default_credentials(self.app, &self.warnings);
        spawn_iam(self.app, self.object(), self.env_bootstrap.take());
        spawn_background_init(self.app, self.object(), self.warnings.clone(), self.config_error.take());
        Ok(())
    }

/// The metrics of the resources and the readiness message to systemd.
    pub(super) async fn start_metrics(&self) -> BootResult<()> {
        let app = self.app;
        spawn_supervised("resource metrics collection", GLOBAL_CONTEXT.to_token(), move || async move {
            bootstrap_trace(app, "startResourceMetricsCollection", async { collect_resource_metrics_every(app, &GLOBAL_CONTEXT, RESOURCE_METRICS_COLLECTION_INTERVAL).await }).await
        });
        let _ = sd_notify::notify(&[sd_notify::NotifyState::Ready]);
        Ok(())
    }
}

use crate::prelude::Result;
use crate::sr_deps_ports::SrDepsPorts;
use crate::{
    ConfigError, GLOBAL_CONTEXT, ObjectLayer, SrState, delete_config, read_config, repl_log_if,
    repl_log_once_if, save_config,
};
use s3lite_service_core::cmd::SrDeps;
use anyhow::anyhow;
use s3lite_ctx::Ctx;
use s3lite_rt::supervisor::spawn_supervised;
use std::sync::Arc;
use std::time::Duration;
use serde::Deserialize;
use crate::internal::logger;
use crate::site_replication::SiteReplicationSys;
use crate::site_replication::err_sr::{err_eq, error_matches, get_sr_state_file_path};
use crate::site_replication::constants::{ERR_SR_OBJECT_LAYER_NOT_READY, SR_STATE_FORMAT_VERSION1};
use crate::site_replication::sr_state_data::SrStateData;

impl SiteReplicationSys {
/// The object layer of the process; an error while the boot has not installed it yet.
    pub fn object_layer(&self) -> Result<Arc<dyn ObjectLayer>> {
        self.deps().object_layer().ok_or_else(|| ERR_SR_OBJECT_LAYER_NOT_READY.clone().into())
    }

pub fn set_deps(&self, deps: SrDeps) {
        let _ = self.deps.set(deps);
    }

pub fn deps(&self) -> SrDeps {
        *self.deps.get().expect("the site replication system is wired by `wire` before it is used")
    }

/// The deployment ID of this cluster.
    pub fn deployment_id(&self) -> String {
        self.deps().app.host_ports().node.deployment_id()
    }
}

impl SiteReplicationSys {
// c.Lock() / c.Unlock() / c.RLock() / c.RUnlock() of the embedded RWMutex
    pub fn lock_exclusive(&self) -> parking_lot::RwLockWriteGuard<'_, ()> {
        self.rw_mutex.write()
    }

pub fn r_lock(&self) -> parking_lot::RwLockReadGuard<'_, ()> {
        self.rw_mutex.read()
    }

/// Init - initialize the site replication manager.
    pub async fn initialize(self: Arc<Self>, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>) -> Result<()> {
        let ctx: tokio_util::sync::CancellationToken = ctx.to_token();
        self.start_heal_once(ctx, obj_api.clone());
        if !self.load_state_until_ready(&obj_api).await {
            return Ok(());
        }
        let _read_guard = self.r_lock();
        if *self.enabled.read() {
            logger::info("Cluster replication initialized", &[]);
        }
        Ok(())
    }

/// Starts the healing loop, once for the lifetime of the system.
    pub(super) fn start_heal_once(self: &Arc<Self>, ctx: tokio_util::sync::CancellationToken, obj_api: Arc<dyn ObjectLayer>) {
        let site = self.clone();
        self.heal_once.call_once(move || {
            spawn_supervised("site replication heal", ctx.clone(), move || site.clone().start_heal_routine(site.deps().repl, ctx.clone(), obj_api.clone()));
        });
    }

/// Loads the state from disk, retrying with a random pause until it works. `false` when there is no state on disk.
    pub(super) async fn load_state_until_ready(&self, obj_api: &Arc<dyn ObjectLayer>) -> bool {
        loop {
            match self.load_from_disk(obj_api).await {
                Ok(()) => return true,
                Err(err) if err_eq(&err, &ConfigError::NotFound) => return false,
                Err(err) => {
                    repl_log_once_if(&GLOBAL_CONTEXT, anyhow!("unable to initialize site replication subsystem: ({err})"), "site-relication-init", &[]);
                    let random_fraction: f64 = rand::random::<f64>();
                    // Make sure to sleep at least a second to avoid high CPU ticks.
                    tokio::time::sleep(std::cmp::max(Duration::from_secs_f64(random_fraction * 60.0), Duration::from_secs(1))).await;
                }
            }
        }
    }

pub async fn load_from_disk(&self, obj_api: &Arc<dyn ObjectLayer>) -> Result<()> {
        let buffer = match read_config(&GLOBAL_CONTEXT, obj_api, &get_sr_state_file_path()).await {
            Ok(buffer) => buffer,
            Err(error) => {
                if error_matches(&error, &ConfigError::NotFound) {
                    let _g = self.lock_exclusive();
                    *self.state.write() = SrState::default();
                    *self.enabled.write() = false;
                }
                return Err(error);
            }
        };

        // attempt to read just the version key in the state file to ensure we
        // are reading a compatible version.
        #[derive(Deserialize)]
        struct Ver {
            #[serde(rename = "version")]
            version: i32,
        }
        let ver: Ver = serde_json::from_slice(&buffer)?;
        if ver.version != SR_STATE_FORMAT_VERSION1 {
            return Err(anyhow!("Unexpected ClusterRepl state version: {}", ver.version));
        }

        let sdata: SrStateData = serde_json::from_slice(&buffer)?;

        let _g = self.lock_exclusive();
        *self.state.write() = sdata.sr_state;
        *self.enabled.write() = !self.state.read().peers.is_empty();
        Ok(())
    }

pub async fn save_to_disk(&self, state: SrState) -> Result<()> {
        let sdata = SrStateData {
            version: SR_STATE_FORMAT_VERSION1,
            sr_state: state.clone(),
        };
        let buffer = sdata.to_stored().unwrap_or_default();

        let obj_api = self.object_layer()?;

        // The scope goes first: a state saved without it is refused deletes until the sites join again.
        self.save_delete_scope(&obj_api, &state, &buffer).await?;
        save_config(&GLOBAL_CONTEXT, &obj_api, &get_sr_state_file_path(), &buffer).await?;

        for error in self.deps().notification_sys().reload_site_replication_config(&GLOBAL_CONTEXT).await {
            repl_log_if(&GLOBAL_CONTEXT, error, &[]);
        }

        let _g = self.lock_exclusive();
        *self.state.write() = state;
        *self.enabled.write() = !self.state.read().peers.is_empty();
        Ok(())
    }

pub async fn remove_from_disk(&self) -> Result<()> {
        let obj_api = self.object_layer()?;

        delete_config(&GLOBAL_CONTEXT, &obj_api, &get_sr_state_file_path()).await?;

        for error in self.deps().notification_sys().reload_site_replication_config(&GLOBAL_CONTEXT).await {
            repl_log_if(&GLOBAL_CONTEXT, error, &[]);
        }

        let _g = self.lock_exclusive();
        *self.state.write() = SrState::default();
        *self.enabled.write() = false;
        Ok(())
    }
}

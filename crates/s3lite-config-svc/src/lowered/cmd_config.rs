//! Items lowered out of `cmd/config` so that the crates form a DAG (services split, phase A).

use crate::cmd::{
    AppState, AuthCtx, ConfigApplier, bootstrap_trace_msg, decrypt_data_with,
    read_config, read_config_without_migrate_with, save_config,
};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_etcd::cmd::ConfigError;
use anyhow::Result;
use serde::Serialize;
use s3lite_ctx::Ctx;
use crate::internal::config;
use s3lite_crypto::internal::kms;
use s3lite_kernel::domain::kernel::{pathx, sysdirs::SysDirs, vendor::Vendor};
use crate::lowered::stored_config::stored_form;
// moved down into s3lite-types `reloc::misc` (the local drive creates the config volume)
pub use s3lite_types::reloc::misc::{SYS_CONFIG_FILE, SYS_CONFIG_PREFIX};


pub async fn save_server_config_with<T: Serialize + ?Sized>(auth: &AuthCtx<'_>, ctx: &Ctx, obj_api: &dyn ObjectLayer, cfg: &T) -> Result<()> {
    // (the work is not generic: the types of the callers' configurations do not make an instance each)
    save_server_config_data(auth, ctx, obj_api, serde_json::to_vec(cfg).map_err(anyhow::Error::from)).await
}

/// Saves the configuration in its serialised form (or the reason it could not be serialised), sealed with the KMS when there is one.
pub async fn save_server_config_data(auth: &AuthCtx<'_>, ctx: &Ctx, obj_api: &dyn ObjectLayer, serialised: Result<Vec<u8>>) -> Result<()> {
    let mut data = serialised?;

    let config_file = pathx::join(&[SYS_CONFIG_PREFIX, SYS_CONFIG_FILE]);
    // only a volume that is not the product's native one is shared with another server; the native name is the default
    // profile's whichever profile runs (a profile falls back to it when the drives hold only that)
    if obj_api.sys_dirs() != &SysDirs::for_vendor(&Vendor::default()) {
        data = keep_what_another_server_stored(auth, ctx, obj_api, &config_file, data).await?;
    }
    if let Some(kms_inst) = auth.host.kms.kms() {
        data = config::encrypt_bytes(&kms_inst, &data, &kms::Context::from([
            (obj_api.sys_dirs().meta().to_string(), pathx::join(&[obj_api.sys_dirs().meta(), &config_file])),
        ])).await?;
    }
    save_config(ctx, &obj_api, &config_file, &data).await
}

/// `data` with what the stored configuration says and this server does not know (see [`stored_form`]). A configuration that is
/// stored but cannot be opened or read is an error: saving over it would lose what only it holds. No configuration yet is none.
async fn keep_what_another_server_stored(auth: &AuthCtx<'_>, ctx: &Ctx, obj_api: &dyn ObjectLayer, config_file: &str, data: Vec<u8>) -> Result<Vec<u8>> {
    let stored = match read_config(ctx, &obj_api, config_file).await {
        Ok(stored) => stored,
        // nothing stored yet: nothing to keep, but a key of our own without a value is still left out
        Err(error) if s3lite_errkit::has(&error, &ConfigError::NotFound) => return stored_form(data, b"{}"),
        Err(error) => return Err(error),
    };
    let previous = decrypt_data_with(auth, ctx, &stored, config_file).await?;
    stored_form(data, &previous)
}

/// data is optional. If nil it will be loaded from backend.
pub async fn read_server_config_with(app: &AppState, ctx: &Ctx, obj_api: &dyn ObjectLayer, data: &[u8]) -> Result<config::Config> {
    let auth = AuthCtx::of(app);
    let mut srv_cfg = config::new();
    let mut data: Vec<u8> = data.to_vec();
    if data.is_empty() {
        let config_file = pathx::join(&[SYS_CONFIG_PREFIX, SYS_CONFIG_FILE]);
        data = match read_config(ctx, &obj_api, &config_file).await {
            Ok(content) => content,
            Err(error) => {
                if s3lite_errkit::has(&error, &ConfigError::NotFound) {
                    ConfigApplier::new(app).lookup_configs(&mut srv_cfg, obj_api).await;
                    return Ok(srv_cfg);
                }
                return Err(error);
            }
        };

        data = match decrypt_data_with(&auth, ctx, &data, &config_file).await {
            Ok(decrypted) => decrypted,
            Err(error) => {
                ConfigApplier::new(app).lookup_configs(&mut srv_cfg, obj_api).await;
                return Err(error);
            }
        };
    }

    // json := jsoniter.ConfigCompatibleWithStandardLibrary
    srv_cfg = serde_json::from_slice(&data)?;

    // Add any missing entries
    Ok(srv_cfg.merge())
}

/// ConfigSys - config system.
pub struct ConfigSys {
    pub app: &'static AppState,
}

impl ConfigSys {
    /// Init - initializes config system from config.json.
    pub async fn initialize(&self, obj_api: &dyn ObjectLayer) -> Result<()> {
        init_config_with(self.app, obj_api).await
    }
}

/// Initialize and load config from remote etcd or local config directory
pub async fn init_config_with(app: &AppState, obj_api: &dyn ObjectLayer) -> Result<()> {
    bootstrap_trace_msg(app, "load the configuration");
    let res: Result<()> = async {
        let mut srv_cfg = read_config_without_migrate_with(app, &GLOBAL_CONTEXT, obj_api).await?;

        bootstrap_trace_msg(app, "lookup the configuration");

        // Override any values from ENVs.
        ConfigApplier::new(app).lookup_configs(&mut srv_cfg, obj_api).await;

        // hold the mutex lock before a new config is assigned.
        ConfigApplier::new(app).set_server_config(srv_cfg);

        Ok(())
    }.await;
    // defer func() { if err != nil { bootstrapTraceMsg(app, ...) } }()
    if let Err(error) = &res {
        bootstrap_trace_msg(app, &format!("loading configuration failed: {error}"));
    }
    res
}

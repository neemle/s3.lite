//! Items lowered out of `cmd/config` so that the crates form a DAG (services split, phase A).

use crate::cmd::{
    AppState, AuthCtx, ConfigApplier, bootstrap_trace_msg, decrypt_data_with,
    read_config_object, read_config_with_metadata, read_config_without_migrate_with, save_config, save_config_with_opts,
};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::cmd::{CheckPreconditionFn, ObjectOptions};
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_etcd::cmd::ConfigError;
use anyhow::{Result, anyhow};
use serde::Serialize;
use s3lite_ctx::Ctx;
use crate::internal::config;
use s3lite_crypto::internal::kms;
use s3lite_kernel::domain::kernel::{pathx, sysdirs::SysDirs, vendor::Vendor};
use crate::lowered::stored_config::stored_form;
// moved down into s3lite-types `reloc::misc` (the local drive creates the config volume)
pub use s3lite_types::reloc::misc::{SYS_CONFIG_FILE, SYS_CONFIG_PREFIX};


pub async fn save_server_config_with<T: Serialize + ?Sized>(auth: &AuthCtx<'_>, ctx: &Ctx, obj_api: &dyn ObjectLayer, cfg: &T) -> Result<()> {
    save_server_config_data(auth, ctx, obj_api, serde_json::to_vec(cfg).map_err(anyhow::Error::from)).await
}

/// [`save_server_config_with`] for a caller that read the stored configuration just before ([`read_server_config_and_stored`]):
/// what it read stands for the stored configuration, so a volume shared with another server is not read a second time.
pub async fn save_server_config_after_read<T: Serialize + ?Sized>(auth: &AuthCtx<'_>, ctx: &Ctx, obj_api: &dyn ObjectLayer, cfg: &T, read: Option<&[u8]>) -> Result<()> {
    // (the work is not generic: the types of the callers' configurations do not make an instance each)
    save_serialised_config(auth, ctx, obj_api, serde_json::to_vec(cfg).map_err(anyhow::Error::from), read.map(|read| (read, None))).await
}

/// The stored configuration an edit read: the document (opened) and the ETag of the object it came from.
pub struct StoredConfig {
    pub bytes: Vec<u8>,
    pub etag: String,
}

/// [`save_server_config_after_read`] for an edit: the save is made only if the object that was read is still the one stored (a
/// replacement in between is a precondition failure, and what was stored by it stays). Nothing read (nothing stored yet, or the
/// document was given) is not conditional.
pub async fn save_server_config_if_unchanged<T: Serialize + ?Sized>(auth: &AuthCtx<'_>, ctx: &Ctx, obj_api: &dyn ObjectLayer, cfg: &T, read: Option<&StoredConfig>) -> Result<()> {
    save_serialised_config(auth, ctx, obj_api, serde_json::to_vec(cfg).map_err(anyhow::Error::from), read.map(|read| (read.bytes.as_slice(), Some(read.etag.as_str())))).await
}

/// The condition that the stored object still has the ETag `etag`: true when it has not (the check of a write that failed).
fn etag_changed(etag: &str) -> CheckPreconditionFn {
    let etag = etag.to_string();
    std::sync::Arc::new(move |stored| {
        let changed = stored.e_tag != etag;
        Box::pin(async move { changed })
    })
}

/// Saves the configuration in its serialised form (or the reason it could not be serialised), sealed with the KMS when there is one.
pub async fn save_server_config_data(auth: &AuthCtx<'_>, ctx: &Ctx, obj_api: &dyn ObjectLayer, serialised: Result<Vec<u8>>) -> Result<()> {
    save_serialised_config(auth, ctx, obj_api, serialised, None).await
}

async fn save_serialised_config(auth: &AuthCtx<'_>, ctx: &Ctx, obj_api: &dyn ObjectLayer, serialised: Result<Vec<u8>>, read: Option<(&[u8], Option<&str>)>) -> Result<()> {
    let mut data = serialised?;

    let config_file = pathx::join(&[SYS_CONFIG_PREFIX, SYS_CONFIG_FILE]);
    // only a volume that is not the product's native one is shared with another server; the native name is the default
    // profile's whichever profile runs (a profile falls back to it when the drives hold only that)
    if obj_api.sys_dirs() != &SysDirs::for_vendor(&Vendor::default()) {
        data = match read {
            Some((previous, _)) => stored_form(data, previous)?,
            None => keep_what_another_server_stored(auth, ctx, obj_api, &config_file, data).await?,
        };
    }
    if let Some(kms_inst) = auth.host.kms.kms() {
        data = config::encrypt_bytes(&kms_inst, &data, &kms::Context::from([
            (obj_api.sys_dirs().meta().to_string(), pathx::join(&[obj_api.sys_dirs().meta(), &config_file])),
        ])).await?;
    }
    let Some(etag) = read.and_then(|(_, etag)| etag) else {
        return save_config(ctx, &obj_api, &config_file, &data).await;
    };
    let options = ObjectOptions { max_parity: true, check_precond_fn: Some(etag_changed(etag)), has_if_match: true, ..Default::default() };
    save_config_with_opts(ctx, &obj_api, &config_file, &data, options).await
}

/// `data` with what the stored configuration says and this server does not know (see [`stored_form`]). A configuration that is
/// stored but cannot be opened or read, or that is stored and empty, is an error: saving over it would lose what only it holds.
/// No configuration yet is none.
async fn keep_what_another_server_stored(auth: &AuthCtx<'_>, ctx: &Ctx, obj_api: &dyn ObjectLayer, config_file: &str, data: Vec<u8>) -> Result<Vec<u8>> {
    let stored = match read_config_object(ctx, &obj_api, config_file, ObjectOptions::default()).await? {
        Some((stored, _)) if !stored.is_empty() => stored,
        Some(_) => return Err(anyhow!("the stored configuration {config_file} is empty: it is not overwritten, as it is not known what it was")),
        // nothing stored yet: nothing to keep, but a key of our own without a value is still left out
        None => return stored_form(data, b"{}"),
    };
    let previous = decrypt_data_with(auth, ctx, &stored, config_file).await?;
    stored_form(data, &previous)
}

/// data is optional. If nil it will be loaded from backend.
pub async fn read_server_config_with(app: &AppState, ctx: &Ctx, obj_api: &dyn ObjectLayer, data: &[u8]) -> Result<config::Config> {
    Ok(read_server_config_and_stored(&ConfigApplier::new(app), ctx, obj_api, data).await?.0)
}

/// [`read_server_config_with`], and the stored configuration (opened) when this call read it: none when `data` was given or
/// nothing is stored. A save that follows hands it to [`save_server_config_after_read`]. `applier` is the server's, for the
/// settings that are not stored.
pub async fn read_server_config_and_stored(applier: &ConfigApplier<'_>, ctx: &Ctx, obj_api: &dyn ObjectLayer, data: &[u8]) -> Result<(config::Config, Option<Vec<u8>>)> {
    let (config, stored) = read_server_config_for_edit(applier, ctx, obj_api, data).await?;
    Ok((config, stored.map(|stored| stored.bytes)))
}

/// [`read_server_config_and_stored`] with the ETag of the object, for a save that must not overwrite a newer one
/// ([`save_server_config_if_unchanged`]).
pub async fn read_server_config_for_edit(applier: &ConfigApplier<'_>, ctx: &Ctx, obj_api: &dyn ObjectLayer, data: &[u8]) -> Result<(config::Config, Option<StoredConfig>)> {
    let auth = AuthCtx::of(applier.app);
    let mut srv_cfg = config::new();
    let mut data: Vec<u8> = data.to_vec();
    let mut stored = None;
    if data.is_empty() {
        let config_file = pathx::join(&[SYS_CONFIG_PREFIX, SYS_CONFIG_FILE]);
        let (content, info) = match read_config_with_metadata(ctx, &obj_api, &config_file, ObjectOptions::default()).await {
            Ok(read) => read,
            Err(error) => {
                if s3lite_errkit::has(&error, &ConfigError::NotFound) {
                    applier.lookup_configs(&mut srv_cfg, obj_api).await;
                    return Ok((srv_cfg, None));
                }
                return Err(error);
            }
        };

        data = match decrypt_data_with(&auth, ctx, &content, &config_file).await {
            Ok(decrypted) => decrypted,
            Err(error) => {
                applier.lookup_configs(&mut srv_cfg, obj_api).await;
                return Err(error);
            }
        };
        stored = Some(StoredConfig { bytes: data.clone(), etag: info.e_tag });
    }

    // json := jsoniter.ConfigCompatibleWithStandardLibrary
    srv_cfg = serde_json::from_slice(&data)?;

    // Add any missing entries
    Ok((srv_cfg.merge(), stored))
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

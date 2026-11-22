//! PORT OF go-src/cmd/config.go (227 lines)
#![warn(unused_must_use)]
use s3lite_service_core::cmd::AppState;
use s3lite_service_core::cmd::AuthCtx;
use crate::ConfigApplier;
use s3lite_etcd::cmd::ConfigError;
use s3lite_service_core::cmd::MAX_OBJECT_LIST;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use anyhow::Result;
use s3lite_service_core::cmd::SYS_CONFIG_FILE;
use serde::Serialize;
use s3lite_service_core::cmd::bootstrap_trace_msg;
use s3lite_service_core::cmd::decrypt_data_with;
use s3lite_types::reloc::misc::must_get_uuid;
use s3lite_service_core::cmd::read_config;
use crate::read_config_without_migrate_with;
use s3lite_service_core::cmd::save_config;
use s3lite_ctx::Ctx;
use crate::internal::config;
use s3lite_crypto::internal::kms;
use s3lite_admin_types as admin_types;
use s3lite_kernel::domain::kernel::pathx;

// moved down into s3lite-types `reloc::misc` (the local drive creates the config volume)
pub use s3lite_types::reloc::misc::SYS_CONFIG_PREFIX;
pub const KV_PREFIX: &str = ".kv";

// Captures all the previous SetKV operations and allows rollback.
pub const SYS_CONFIG_HISTORY_PREFIX: &str = const_format::concatcp!(SYS_CONFIG_PREFIX, "/history");


pub async fn list_server_config_history(auth: &AuthCtx<'_>, ctx: &Ctx, obj_api: &dyn ObjectLayer, with_data: bool, count: i32) -> Result<Vec<admin_types::ConfigHistoryEntry>> {
    let mut count = count;
    let mut config_history: Vec<admin_types::ConfigHistoryEntry> = Vec::new();

    // List all kvs
    let mut marker = String::new();
    loop {
        let res = obj_api.list_objects(ctx, ListObjectsArgs { bucket: obj_api.sys_dirs().meta(), prefix: SYS_CONFIG_HISTORY_PREFIX, marker: &marker, delimiter: "", max_keys: MAX_OBJECT_LIST as i32 }).await?;
        for object in res.objects.iter() {
            let Some(history_entry) = config_history_entry(auth, ctx, obj_api, object, with_data).await else {
                continue;
            };
            config_history.push(history_entry);
            count -= 1;
            if count == 0 {
                break;
            }
        }
        // The count stops the listing, not only the page it is reached in.
        if count == 0 || !res.is_truncated {
            // We are done here
            break;
        }
        marker = res.next_marker.clone();
    }
    config_history.sort_by(|earlier, later| earlier.create_time.cmp(&later.create_time));
    Ok(config_history)
}

/// The history entry of a config history file; none when the file is not readable or cannot be loaded.
async fn config_history_entry(auth: &AuthCtx<'_>, ctx: &Ctx, obj_api: &dyn ObjectLayer, object: &ObjectInfo, with_data: bool) -> Option<admin_types::ConfigHistoryEntry> {
    let mut history_entry = admin_types::ConfigHistoryEntry {
        restore_id: pathx::base(&object.name).trim_end_matches(KV_PREFIX).to_string(),
        create_time: object.mod_time.clone(), // ModTime is createTime for config history entries.
        ..Default::default()
    };
    if with_data {
        let data = read_config(ctx, &obj_api, &object.name).await.ok()?;
        let data = decrypt_data_with(auth, ctx, &data, &object.name).await.ok()?;
        history_entry.data = String::from_utf8_lossy(&data).to_string();
    }
    Some(history_entry)
}

pub async fn del_server_config_history(ctx: &Ctx, obj_api: &dyn ObjectLayer, uuid_kv: &str) -> Result<()> {
    let history_file = path_join(&[SYS_CONFIG_HISTORY_PREFIX, &format!("{uuid_kv}{KV_PREFIX}")]);
    obj_api.delete_object(ctx, obj_api.sys_dirs().meta(), &history_file, ObjectOptions {
        delete_prefix: true,
        delete_prefix_object: true, // use prefix delete on exact object (this is an optimization to avoid fan-out calls)
        ..Default::default()
    }).await?;
    Ok(())
}

pub async fn read_server_config_history(auth: &AuthCtx<'_>, ctx: &Ctx, obj_api: &dyn ObjectLayer, uuid_kv: &str) -> Result<Vec<u8>> {
    let history_file = path_join(&[SYS_CONFIG_HISTORY_PREFIX, &format!("{uuid_kv}{KV_PREFIX}")]);
    let data = read_config(ctx, &obj_api, &history_file).await?;

    decrypt_data_with(auth, ctx, &data, &history_file).await
}

pub async fn save_server_config_history_with(cfg: &ConfigState, ctx: &Ctx, obj_api: &dyn ObjectLayer, kv: Vec<u8>) -> Result<()> {
    let mut kv = kv;
    let uuid_kv = format!("{}{}", must_get_uuid(), KV_PREFIX);
    let history_file = path_join(&[SYS_CONFIG_HISTORY_PREFIX, &uuid_kv]);

    if let Some(kms_inst) = cfg.kms.read().clone() {
        kv = config::encrypt_bytes(&kms_inst, &kv, &kms::Context::from([
            (obj_api.sys_dirs().meta().to_string(), pathx::join(&[obj_api.sys_dirs().meta(), &history_file])),
        ])).await?;
    }
    save_config(ctx, &obj_api, &history_file, &kv).await
}

pub async fn save_server_config_with<T: Serialize + ?Sized>(state: &ConfigState, ctx: &Ctx, obj_api: &dyn ObjectLayer, cfg: &T) -> Result<()> {
    let mut data = serde_json::to_vec(cfg)?;

    let config_file = pathx::join(&[SYS_CONFIG_PREFIX, SYS_CONFIG_FILE]);
    if let Some(kms_inst) = state.kms.read().clone() {
        data = config::encrypt_bytes(&kms_inst, &data, &kms::Context::from([
            (obj_api.sys_dirs().meta().to_string(), pathx::join(&[obj_api.sys_dirs().meta(), &config_file])),
        ])).await?;
    }
    save_config(ctx, &obj_api, &config_file, &data).await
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
    app: &'static AppState,
}

impl ConfigSys {
    /// Init - initializes config system from config.json.
    pub async fn initialize(&self, obj_api: &dyn ObjectLayer) -> Result<()> {
        init_config_with(self.app, obj_api).await
    }
}


/// NewConfigSysWith - creates the config system over the given process state.
pub fn new_config_sys_with(app: &'static AppState) -> ConfigSys {
    ConfigSys { app }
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

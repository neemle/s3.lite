//! PORT OF go-src/cmd/config.go (227 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use s3lite_auth::auth;
use s3lite_bucket_types::config_documents::ObjectDeleter;
use s3lite_erasure::env::EngineHost;
use s3lite_host_ports::host::HostPorts;
use s3lite_ports::ports::object::{ListObjectsArgs, ObjectLayer};
use s3lite_service_core::cmd::cfg;
use s3lite_service_core::cmd::hub_ports::{KmsAccess, MetacacheHost};
use base64::Engine as _;
use crate::ReaderPtr as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::cmd::AppState;
use crate::cmd::AuthCtx;
use crate::cmd::ConfigSys;
use crate::cmd::MAX_OBJECT_LIST;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use anyhow::Result;
use crate::cmd::decrypt_data_with;
use s3lite_types::reloc::misc::must_get_uuid;
use crate::cmd::read_config;
use crate::cmd::save_config;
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

pub async fn save_server_config_history_with(cfg: HostPorts<'_>, ctx: &Ctx, obj_api: &dyn ObjectLayer, kv: Vec<u8>) -> Result<()> {
    let mut kv = kv;
    let uuid_kv = format!("{}{}", must_get_uuid(), KV_PREFIX);
    let history_file = path_join(&[SYS_CONFIG_HISTORY_PREFIX, &uuid_kv]);

    if let Some(kms_inst) = cfg.kms.kms() {
        kv = config::encrypt_bytes(&kms_inst, &kv, &kms::Context::from([
            (obj_api.sys_dirs().meta().to_string(), pathx::join(&[obj_api.sys_dirs().meta(), &history_file])),
        ])).await?;
    }
    save_config(ctx, &obj_api, &history_file, &kv).await
}






/// NewConfigSysWith - creates the config system over the given process state.
pub fn new_config_sys_with(app: &'static AppState) -> ConfigSys {
    ConfigSys { app }
}


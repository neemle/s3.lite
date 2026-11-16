//! PORT OF go-src/cmd/config.go (227 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::internal::config;
use crate::internal::kms;
use crate::madmin;
use crate::vendor::errors; // Go stdlib errors: Is / Join
use crate::domain::kernel::pathx;

// moved down into s3lite-types `reloc::misc` (the local drive creates the config volume)
pub use s3lite_types::reloc::misc::{sysConfigBucket, sysConfigPrefix};
pub const kvPrefix: &str = ".kv";

// Captures all the previous SetKV operations and allows rollback.
pub const sysConfigHistoryPrefix: &str = const_format::concatcp!(sysConfigPrefix, "/history");

// s3.lite configuration file.
pub const sysConfigFile: &str = "config.json";

pub async fn listServerConfigHistory(ctx: &Ctx, objAPI: &dyn ObjectLayer, withData: bool, count: i32) -> Result<Vec<madmin::ConfigHistoryEntry>> {
    let mut count = count;
    let mut configHistory: Vec<madmin::ConfigHistoryEntry> = Vec::new();

    // List all kvs
    let mut marker = String::new();
    loop {
        let res = objAPI.ListObjects(ctx, ListObjectsArgs { bucket: sysMetaBucket, prefix: sysConfigHistoryPrefix, marker: &marker, delimiter: "", maxKeys: maxObjectList as i32 }).await?;
        for obj in res.Objects.iter() {
            let mut cfgEntry = madmin::ConfigHistoryEntry {
                RestoreID: pathx::base(&obj.Name).trim_end_matches(kvPrefix).to_string(),
                CreateTime: obj.ModTime.clone(), // ModTime is createTime for config history entries.
                ..Default::default()
            };
            if withData {
                let data = match readConfig(ctx, &objAPI, &obj.Name).await {
                    Ok(d) => d,
                    Err(_) => {
                        // ignore history file if not readable.
                        continue;
                    }
                };

                let data = match decryptData(ctx, &data, &obj.Name).await {
                    Ok(d) => d,
                    Err(_) => {
                        // ignore history file that cannot be loaded.
                        continue;
                    }
                };

                cfgEntry.Data = String::from_utf8_lossy(&data).to_string();
            }
            configHistory.push(cfgEntry);
            count -= 1;
            if count == 0 {
                break;
            }
        }
        if !res.IsTruncated {
            // We are done here
            break;
        }
        marker = res.NextMarker.clone();
    }
    configHistory.sort_by(|a, b| a.CreateTime.cmp(&b.CreateTime));
    Ok(configHistory)
}

pub async fn delServerConfigHistory(ctx: &Ctx, objAPI: &dyn ObjectLayer, uuidKV: &str) -> Result<()> {
    let historyFile = pathJoin(&[sysConfigHistoryPrefix, &format!("{}{}", uuidKV, kvPrefix)]);
    objAPI.DeleteObject(ctx, sysMetaBucket, &historyFile, ObjectOptions {
        DeletePrefix: true,
        DeletePrefixObject: true, // use prefix delete on exact object (this is an optimization to avoid fan-out calls)
        ..Default::default()
    }).await?;
    Ok(())
}

pub async fn readServerConfigHistory(ctx: &Ctx, objAPI: &dyn ObjectLayer, uuidKV: &str) -> Result<Vec<u8>> {
    let historyFile = pathJoin(&[sysConfigHistoryPrefix, &format!("{}{}", uuidKV, kvPrefix)]);
    let data = readConfig(ctx, &objAPI, &historyFile).await?;

    decryptData(ctx, &data, &historyFile).await
}

pub async fn saveServerConfigHistory(ctx: &Ctx, objAPI: &dyn ObjectLayer, kv: Vec<u8>) -> Result<()> {
    saveServerConfigHistoryWith(&app().cfg, ctx, objAPI, kv).await
}

pub async fn saveServerConfigHistoryWith(cfg: &ConfigState, ctx: &Ctx, objAPI: &dyn ObjectLayer, kv: Vec<u8>) -> Result<()> {
    let mut kv = kv;
    let uuidKV = format!("{}{}", mustGetUUID(), kvPrefix);
    let historyFile = pathJoin(&[sysConfigHistoryPrefix, &uuidKV]);

    if let Some(kmsInst) = cfg.kms.read().clone() {
        kv = config::EncryptBytes(&kmsInst, &kv, &kms::Context::from([
            (sysMetaBucket.to_string(), pathx::join(&[sysMetaBucket, &historyFile])),
        ])).await?;
    }
    saveConfig(ctx, &objAPI, &historyFile, &kv).await
}

pub async fn saveServerConfig<T: Serialize + ?Sized>(ctx: &Ctx, objAPI: &dyn ObjectLayer, cfg: &T) -> Result<()> {
    saveServerConfigWith(&app().cfg, ctx, objAPI, cfg).await
}

pub async fn saveServerConfigWith<T: Serialize + ?Sized>(state: &ConfigState, ctx: &Ctx, objAPI: &dyn ObjectLayer, cfg: &T) -> Result<()> {
    let mut data = serde_json::to_vec(cfg)?;

    let configFile = pathx::join(&[sysConfigPrefix, sysConfigFile]);
    if let Some(kmsInst) = state.kms.read().clone() {
        data = config::EncryptBytes(&kmsInst, &data, &kms::Context::from([
            (sysMetaBucket.to_string(), pathx::join(&[sysMetaBucket, &configFile])),
        ])).await?;
    }
    saveConfig(ctx, &objAPI, &configFile, &data).await
}

/// data is optional. If nil it will be loaded from backend.
pub async fn readServerConfig(ctx: &Ctx, objAPI: &dyn ObjectLayer, data: &[u8]) -> Result<config::Config> {
    readServerConfigWith(app(), ctx, objAPI, data).await
}

pub async fn readServerConfigWith(app: &AppState, ctx: &Ctx, objAPI: &dyn ObjectLayer, data: &[u8]) -> Result<config::Config> {
    let auth = AuthCtx::new(&app.iam, &app.cfg);
    let mut srvCfg = config::New();
    let mut data: Vec<u8> = data.to_vec();
    if data.len() == 0 {
        let configFile = pathx::join(&[sysConfigPrefix, sysConfigFile]);
        data = match readConfig(ctx, &objAPI, &configFile).await {
            Ok(d) => d,
            Err(err) => {
                if s3lite_errkit::has(&err, &ConfigError::NotFound) {
                    ConfigApplier::new(app).lookupConfigs(&mut srvCfg, Some(objAPI)).await;
                    return Ok(srvCfg);
                }
                return Err(err);
            }
        };

        data = match decryptDataWith(&auth, ctx, &data, &configFile).await {
            Ok(d) => d,
            Err(err) => {
                ConfigApplier::new(app).lookupConfigs(&mut srvCfg, Some(objAPI)).await;
                return Err(err);
            }
        };
    }

    // json := jsoniter.ConfigCompatibleWithStandardLibrary
    srvCfg = serde_json::from_slice(&data)?;

    // Add any missing entries
    Ok(srvCfg.Merge())
}

/// ConfigSys - config system.
pub struct ConfigSys {
    app: &'static AppState,
}

impl ConfigSys {
    /// Init - initializes config system from config.json.
    pub async fn Init(&self, objAPI: Option<&dyn ObjectLayer>) -> Result<()> {
        let objAPI = match objAPI {
            None => return Err(RequestError::InvalidArgument.into()),
            Some(o) => o,
        };

        initConfigWith(self.app, Some(objAPI)).await
    }
}

/// NewConfigSys - creates new config system object.
pub fn NewConfigSys() -> ConfigSys {
    NewConfigSysWith(app())
}

/// NewConfigSysWith - creates the config system over the given process state.
pub fn NewConfigSysWith(app: &'static AppState) -> ConfigSys {
    ConfigSys { app }
}

/// Initialize and load config from remote etcd or local config directory
pub async fn initConfig(objAPI: Option<&dyn ObjectLayer>) -> Result<()> {
    initConfigWith(app(), objAPI).await
}

pub async fn initConfigWith(app: &AppState, objAPI: Option<&dyn ObjectLayer>) -> Result<()> {
    bootstrapTraceMsg("load the configuration");
    let res: Result<()> = async {
        let objAPI = match objAPI {
            None => return Err(PeerError::ServerNotInitialized.into()),
            Some(o) => o,
        };

        let mut srvCfg = readConfigWithoutMigrateWith(app, &GlobalContext, objAPI).await?;

        bootstrapTraceMsg("lookup the configuration");

        // Override any values from ENVs.
        ConfigApplier::new(app).lookupConfigs(&mut srvCfg, Some(objAPI)).await;

        // hold the mutex lock before a new config is assigned.
        ConfigApplier::new(app).setServerConfig(srvCfg);

        Ok(())
    }.await;
    // defer func() { if err != nil { bootstrapTraceMsg(...) } }()
    if let Err(err) = &res {
        bootstrapTraceMsg(&format!("loading configuration failed: {}", err));
    }
    res
}

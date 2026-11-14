//! PORT OF go-src/cmd/config.go (227 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::context::Context;
use crate::internal::config;
use crate::internal::kms;
use crate::madmin;
use crate::vendor::errors; // Go stdlib errors: Is / Join
use crate::vendor::path; // path

pub const minioConfigPrefix: &str = "config";
pub const minioConfigBucket: &str = const_format::concatcp!(minioMetaBucket, SlashSeparator, minioConfigPrefix);
pub const kvPrefix: &str = ".kv";

// Captures all the previous SetKV operations and allows rollback.
pub const minioConfigHistoryPrefix: &str = const_format::concatcp!(minioConfigPrefix, "/history");

// s3.lite configuration file.
pub const minioConfigFile: &str = "config.json";

pub async fn listServerConfigHistory(ctx: &Context, objAPI: &dyn ObjectLayer, withData: bool, count: i32) -> Result<Vec<madmin::ConfigHistoryEntry>> {
    let mut count = count;
    let mut configHistory: Vec<madmin::ConfigHistoryEntry> = Vec::new();

    // List all kvs
    let mut marker = String::new();
    loop {
        let res = objAPI.ListObjects(ctx, ListObjectsArgs { bucket: minioMetaBucket, prefix: minioConfigHistoryPrefix, marker: &marker, delimiter: "", maxKeys: maxObjectList as i32 }).await?;
        for obj in res.Objects.iter() {
            let mut cfgEntry = madmin::ConfigHistoryEntry {
                RestoreID: path::Base(&obj.Name).trim_end_matches(kvPrefix).to_string(),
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

pub async fn delServerConfigHistory(ctx: &Context, objAPI: &dyn ObjectLayer, uuidKV: &str) -> Result<()> {
    let historyFile = pathJoin(&[minioConfigHistoryPrefix, &format!("{}{}", uuidKV, kvPrefix)]);
    objAPI.DeleteObject(ctx, minioMetaBucket, &historyFile, ObjectOptions {
        DeletePrefix: true,
        DeletePrefixObject: true, // use prefix delete on exact object (this is an optimization to avoid fan-out calls)
        ..Default::default()
    }).await?;
    Ok(())
}

pub async fn readServerConfigHistory(ctx: &Context, objAPI: &dyn ObjectLayer, uuidKV: &str) -> Result<Vec<u8>> {
    let historyFile = pathJoin(&[minioConfigHistoryPrefix, &format!("{}{}", uuidKV, kvPrefix)]);
    let data = readConfig(ctx, &objAPI, &historyFile).await?;

    decryptData(ctx, &data, &historyFile).await
}

pub async fn saveServerConfigHistory(ctx: &Context, objAPI: &dyn ObjectLayer, kv: Vec<u8>) -> Result<()> {
    let mut kv = kv;
    let uuidKV = format!("{}{}", mustGetUUID(), kvPrefix);
    let historyFile = pathJoin(&[minioConfigHistoryPrefix, &uuidKV]);

    if let Some(kmsInst) = GlobalKMS.read().clone() {
        kv = config::EncryptBytes(&kmsInst, &kv, &kms::Context::from([
            (minioMetaBucket.to_string(), path::Join(&[minioMetaBucket, &historyFile])),
        ])).await?;
    }
    saveConfig(ctx, &objAPI, &historyFile, &kv).await
}

pub async fn saveServerConfig<T: Serialize + ?Sized>(ctx: &Context, objAPI: &dyn ObjectLayer, cfg: &T) -> Result<()> {
    let mut data = serde_json::to_vec(cfg)?;

    let configFile = path::Join(&[minioConfigPrefix, minioConfigFile]);
    if let Some(kmsInst) = GlobalKMS.read().clone() {
        data = config::EncryptBytes(&kmsInst, &data, &kms::Context::from([
            (minioMetaBucket.to_string(), path::Join(&[minioMetaBucket, &configFile])),
        ])).await?;
    }
    saveConfig(ctx, &objAPI, &configFile, &data).await
}

/// data is optional. If nil it will be loaded from backend.
pub async fn readServerConfig(ctx: &Context, objAPI: &dyn ObjectLayer, data: &[u8]) -> Result<config::Config> {
    let mut srvCfg = config::New();
    let mut data: Vec<u8> = data.to_vec();
    if data.len() == 0 {
        let configFile = path::Join(&[minioConfigPrefix, minioConfigFile]);
        data = match readConfig(ctx, &objAPI, &configFile).await {
            Ok(d) => d,
            Err(err) => {
                if errors::Is(&err, &errConfigNotFound) {
                    lookupConfigs(&mut srvCfg, Some(objAPI)).await;
                    return Ok(srvCfg);
                }
                return Err(err);
            }
        };

        data = match decryptData(ctx, &data, &configFile).await {
            Ok(d) => d,
            Err(err) => {
                lookupConfigs(&mut srvCfg, Some(objAPI)).await;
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
#[derive(Default)]
pub struct ConfigSys {}

impl ConfigSys {
    /// Init - initializes config system from config.json.
    pub async fn Init(&self, objAPI: Option<&dyn ObjectLayer>) -> Result<()> {
        let objAPI = match objAPI {
            None => return Err(errInvalidArgument.clone().into()),
            Some(o) => o,
        };

        initConfig(Some(objAPI)).await
    }
}

/// NewConfigSys - creates new config system object.
pub fn NewConfigSys() -> ConfigSys {
    ConfigSys {}
}

/// Initialize and load config from remote etcd or local config directory
pub async fn initConfig(objAPI: Option<&dyn ObjectLayer>) -> Result<()> {
    bootstrapTraceMsg("load the configuration");
    let res: Result<()> = async {
        let objAPI = match objAPI {
            None => return Err(errServerNotInitialized.clone().into()),
            Some(o) => o,
        };

        let mut srvCfg = readConfigWithoutMigrate(&GlobalContext, objAPI).await?;

        bootstrapTraceMsg("lookup the configuration");

        // Override any values from ENVs.
        lookupConfigs(&mut srvCfg, Some(objAPI)).await;

        // hold the mutex lock before a new config is assigned.
        {
            let _g = globalServerConfigMu.write();
            *globalServerConfig.write() = Some(srvCfg);
        }

        Ok(())
    }.await;
    // defer func() { if err != nil { bootstrapTraceMsg(...) } }()
    if let Err(err) = &res {
        bootstrapTraceMsg(&format!("loading configuration failed: {}", err));
    }
    res
}

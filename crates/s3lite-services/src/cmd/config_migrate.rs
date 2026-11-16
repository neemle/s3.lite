//! PORT OF go-src/cmd/config-migrate.go (193 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use std::sync::atomic::Ordering;
use crate::internal::config;
use crate::internal::config::compress;
use crate::internal::config::identity::ldap as xldap;
use crate::internal::config::identity::openid;
use crate::internal::config::notify;
use crate::internal::config::policy::opa;
use crate::internal::config::storageclass;
use crate::internal::event::target;
use crate::internal::logger;
use crate::pkg::net as xnet;
use crate::pkg::quick;
use crate::domain::kernel::pathx;
use crate::vendor::errors; // Go stdlib errors: Is

/// Save config file to corresponding backend
pub fn Save<T: Serialize>(configFile: &str, data: &T) -> Result<()> {
    SaveWith(&app().cfg, configFile, data)
}

pub fn SaveWith<T: Serialize>(cfg: &ConfigState, configFile: &str, data: &T) -> Result<()> {
    quick::SaveConfig(data, configFile, &cfg.etcd_client.read().clone())
}

/// Load config from backend
pub fn Load<T: Serialize + serde::de::DeserializeOwned>(configFile: &str, data: &mut T) -> Result<quick::Config> {
    LoadWith(&app().cfg, configFile, data)
}

pub fn LoadWith<T: Serialize + serde::de::DeserializeOwned>(cfg: &ConfigState, configFile: &str, data: &mut T) -> Result<quick::Config> {
    quick::LoadConfig(configFile, &cfg.etcd_client.read().clone(), data)
}

pub async fn readConfigWithoutMigrate(ctx: &Ctx, objAPI: &dyn ObjectLayer) -> Result<config::Config> {
    readConfigWithoutMigrateWith(app(), ctx, objAPI).await
}

pub async fn readConfigWithoutMigrateWith(app: &AppState, ctx: &Ctx, objAPI: &dyn ObjectLayer) -> Result<config::Config> {
    let auth = AuthCtx::new(&app.iam, &app.cfg);
    // Construct path to config.json for the given bucket.
    let configFile = pathx::join(&[sysConfigPrefix, sysConfigFile]);

    let configFiles: Vec<String> = vec![
        getConfigFile(),
        getConfigFile() + ".deprecated",
        configFile.clone(),
    ];

    // newServerCfg := func() (config.Config, error)
    macro_rules! newServerCfg {
        () => {{
            // Initialize server config.
            let srvCfg = newServerConfig();

            return match saveServerConfigWith(&auth.cfg, ctx, objAPI, &srvCfg).await {
                Ok(()) => Ok(srvCfg),
                Err(e) => Err(e),
            };
        }};
    }

    let mut data: Vec<u8> = Vec::new();
    let mut err: Option<Error> = None;

    let mut cfg = serverConfigV33::default();
    for cfgFile in configFiles.iter() {
        err = None;
        if let Err(e) = LoadWith(&auth.cfg, cfgFile, &mut cfg) {
            if !osIsNotExist(&e) && !osIsPermission(&e) {
                return Err(e);
            }
            err = Some(e);
            continue;
        }
        data = serde_json::to_vec(&cfg).unwrap_or_default();
        break;
    }
    if let Some(e) = &err {
        if osIsPermission(e) {
            logger::Info(&format!("Older config found but is not readable {}, proceeding to read config from other places", e), &[]);
        }
    }
    if err.as_ref().map_or(false, |e| osIsNotExist(e) || osIsPermission(e)) || data.len() == 0 {
        data = match readConfig(&GlobalContext, &objAPI, &configFile).await {
            Ok(d) => d,
            Err(e) => {
                // when config.json is not found, then we freshly initialize.
                if s3lite_errkit::has(&e, &ConfigError::NotFound) {
                    newServerCfg!();
                }
                return Err(e);
            }
        };

        data = decryptDataWith(&auth, ctx, &data, &configFile).await?;

        match readServerConfigWith(app, &GlobalContext, objAPI, &data).await {
            Ok(newCfg) => return Ok(newCfg),
            Err(_) => {}
        }

        // Read older `.minio.sys/config/config.json`, if not
        // possible just fail.
        // Go's encoding/json reads `null` into a map/slice/pointer as its zero value (old releases wrote nil
        // maps as null); serde would reject it, so drop the nulls before decoding.
        let parsed = serde_json::from_slice::<serde_json::Value>(&data).and_then(|mut v| {
            strip_json_nulls(&mut v);
            serde_json::from_value::<serverConfigV33>(v)
        });
        match parsed {
            Ok(c) => cfg = c,
            Err(_) => {
                // Unable to parse old JSON simply re-initialize a new one.
                newServerCfg!();
            }
        }
    }

    if !auth.iam.cred_via_env.load(Ordering::SeqCst) && cfg.Credential.IsValid() {
        // Preserve older credential if we do not have
        // root credentials set via environment variable.
        *auth.iam.active_cred.write() = cfg.Credential.clone();
    }

    // Init compression config. For future migration, Compression config needs to be copied over from previous version.
    match cfg.Version.as_str() {
        "29" => {
            // V29 -> V30
            cfg.Compression.Enabled = false;
            cfg.Compression.Extensions = compress::DefaultExtensions.split(config::ValueSeparator).map(|s| s.to_string()).collect();
            cfg.Compression.MimeTypes = compress::DefaultMimeTypes.split(config::ValueSeparator).map(|s| s.to_string()).collect();
        }
        "30" => {
            // V30 -> V31
            cfg.OpenID = openid::Config::default();
            cfg.Policy.OPA = opa::Args {
                URL: Some(xnet::URL::default()),
                AuthToken: String::new(),
                ..Default::default()
            };
        }
        "31" => {
            // V31 -> V32
            cfg.Notify.NSQ = HashMap::new();
            cfg.Notify.NSQ.insert("1".to_string(), target::NSQArgs::default());
        }
        _ => {}
    }

    // Move to latest.
    cfg.Version = "33".to_string();

    let mut newCfg = newServerConfig();

    config::SetRegion(&mut newCfg, &cfg.Region);
    storageclass::SetStorageClass(&mut newCfg, &cfg.StorageClass);

    for (k, loggerArgs) in cfg.Logger.HTTP.iter() {
        logger::SetLoggerHTTP(&mut newCfg, k, loggerArgs.clone());
    }
    for (k, auditArgs) in cfg.Logger.AuditWebhook.iter() {
        logger::SetLoggerHTTPAudit(&mut newCfg, k, auditArgs.clone());
    }

    xldap::SetIdentityLDAP(&mut newCfg, cfg.LDAPServerConfig.clone());
    opa::SetPolicyOPAConfig(&mut newCfg, &cfg.Policy.OPA);
    compress::SetCompressionConfig(&mut newCfg, cfg.Compression.clone());

    for (k, args) in cfg.Notify.AMQP.iter() {
        let _ = notify::SetNotifyAMQP(&mut newCfg, k, args.clone()); // Go ignores the returned error
    }
    for (k, args) in cfg.Notify.Elasticsearch.iter() {
        let _ = notify::SetNotifyES(&mut newCfg, k, args.clone()); // Go ignores the returned error
    }
    for (k, args) in cfg.Notify.Kafka.iter() {
        let _ = notify::SetNotifyKafka(&mut newCfg, k, args.clone()); // Go ignores the returned error
    }
    for (k, args) in cfg.Notify.MQTT.iter() {
        let _ = notify::SetNotifyMQTT(&mut newCfg, k, args.clone()); // Go ignores the returned error
    }
    for (k, args) in cfg.Notify.MySQL.iter() {
        notify::SetNotifyMySQL(&mut newCfg, k, args.clone())?;
    }
    for (k, args) in cfg.Notify.NATS.iter() {
        let _ = notify::SetNotifyNATS(&mut newCfg, k, args.clone()); // Go ignores the returned error
    }
    for (k, args) in cfg.Notify.NSQ.iter() {
        let _ = notify::SetNotifyNSQ(&mut newCfg, k, args.clone()); // Go ignores the returned error
    }
    for (k, args) in cfg.Notify.PostgreSQL.iter() {
        notify::SetNotifyPostgres(&mut newCfg, k, args.clone())?;
    }
    for (k, args) in cfg.Notify.Redis.iter() {
        let _ = notify::SetNotifyRedis(&mut newCfg, k, args.clone()); // Go ignores the returned error
    }
    for (k, args) in cfg.Notify.Webhook.iter() {
        let _ = notify::SetNotifyWebhook(&mut newCfg, k, args.clone()); // Go ignores the returned error
    }

    Ok(newCfg)
}

/// strip_json_nulls removes every `null` object member (recursively): encoding/json treats them as no-ops.
pub fn strip_json_nulls(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::Object(m) => {
            m.retain(|_, x| !x.is_null());
            for x in m.values_mut() {
                strip_json_nulls(x);
            }
        }
        serde_json::Value::Array(a) => {
            for x in a.iter_mut() {
                strip_json_nulls(x);
            }
        }
        _ => {}
    }
}

//! PORT OF go-src/cmd/config-migrate.go (193 lines)
#![warn(unused_must_use)]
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

pub(crate) fn load_with<T: Serialize + serde::de::DeserializeOwned>(cfg: &ConfigState, config_file: &str, data: &mut T) -> Result<quick::Config> {
    quick::load_config(config_file, &cfg.etcd_client.read().clone(), data)
}


pub(crate) async fn read_config_without_migrate_with(app: &AppState, ctx: &Ctx, obj_api: &dyn ObjectLayer) -> Result<config::Config> {
    let auth = AuthCtx::of(app);
    // Construct path to config.json for the given bucket.
    let config_file = pathx::join(&[SYS_CONFIG_PREFIX, SYS_CONFIG_FILE]);

    let config_files: Vec<String> = vec![
        get_config_file(&app.rt),
        get_config_file(&app.rt) + ".deprecated",
        config_file.clone(),
    ];

    // newServerCfg := func() (config.Config, error)
    macro_rules! new_server_cfg {
        () => {{
            // Initialize server config.
            let srv_cfg = new_server_config();

            return match save_server_config_with(&auth.cfg, ctx, obj_api, &srv_cfg).await {
                Ok(()) => Ok(srv_cfg),
                Err(e) => Err(e),
            };
        }};
    }

    let mut data: Vec<u8> = Vec::new();
    let mut err: Option<Error> = None;

    let mut cfg = ServerConfigV33::default();
    for cfg_file in config_files.iter() {
        err = None;
        if let Err(e) = load_with(auth.cfg, cfg_file, &mut cfg) {
            if !os_is_not_exist(&e) && !os_is_permission(&e) {
                return Err(e);
            }
            err = Some(e);
            continue;
        }
        data = serde_json::to_vec(&cfg).unwrap_or_default();
        break;
    }
    if let Some(e) = &err
        && os_is_permission(e) {
            logger::info(&format!("Older config found but is not readable {e}, proceeding to read config from other places"), &[]);
        }
    if err.as_ref().is_some_and(|e| os_is_not_exist(e) || os_is_permission(e)) || data.is_empty() {
        data = match read_config(&GLOBAL_CONTEXT, &obj_api, &config_file).await {
            Ok(d) => d,
            Err(e) => {
                // when config.json is not found, then we freshly initialize.
                if s3lite_errkit::has(&e, &ConfigError::NotFound) {
                    new_server_cfg!();
                }
                return Err(e);
            }
        };

        data = decrypt_data_with(&auth, ctx, &data, &config_file).await?;

        if let Ok(new_cfg) = read_server_config_with(app, &GLOBAL_CONTEXT, obj_api, &data).await { return Ok(new_cfg) }

        // Read older `.minio.sys/config/config.json`, if not
        // possible just fail.
        // Go's encoding/json reads `null` into a map/slice/pointer as its zero value (old releases wrote nil
        // maps as null); serde would reject it, so drop the nulls before decoding.
        let parsed = serde_json::from_slice::<serde_json::Value>(&data).and_then(|mut v| {
            strip_json_nulls(&mut v);
            serde_json::from_value::<ServerConfigV33>(v)
        });
        match parsed {
            Ok(c) => cfg = c,
            Err(_) => {
                // Unable to parse old JSON simply re-initialize a new one.
                new_server_cfg!();
            }
        }
    }

    if !auth.iam.cred_via_env.load(Ordering::SeqCst) && cfg.credential.is_valid() {
        // Preserve older credential if we do not have
        // root credentials set via environment variable.
        *auth.iam.active_cred.write() = cfg.credential.clone();
    }

    // Init compression config. For future migration, Compression config needs to be copied over from previous version.
    match cfg.version.as_str() {
        "29" => {
            // V29 -> V30
            cfg.compression.enabled = false;
            cfg.compression.extensions = compress::DEFAULT_EXTENSIONS.split(config::VALUE_SEPARATOR).map(std::string::ToString::to_string).collect();
            cfg.compression.mime_types = compress::DEFAULT_MIME_TYPES.split(config::VALUE_SEPARATOR).map(std::string::ToString::to_string).collect();
        }
        "30" => {
            // V30 -> V31
            cfg.open_id = openid::Config::default();
            cfg.policy.opa = opa::Args {
                url: Some(xnet::URL::default()),
                auth_token: String::new(),
                ..Default::default()
            };
        }
        "31" => {
            // V31 -> V32
            cfg.notify.nsq = HashMap::new();
            cfg.notify.nsq.insert("1".to_string(), target::NSQArgs::default());
        }
        _ => {}
    }

    // Move to latest.
    cfg.version = "33".to_string();

    let mut new_cfg = new_server_config();

    config::set_region(&mut new_cfg, &cfg.region);
    storageclass::set_storage_class(&mut new_cfg, &cfg.storage_class);

    for (k, logger_args) in cfg.logger.http.iter() {
        logger::set_logger_http(&mut new_cfg, k, logger_args.clone());
    }
    for (k, audit_args) in cfg.logger.audit_webhook.iter() {
        logger::set_logger_http_audit(&mut new_cfg, k, audit_args.clone());
    }

    xldap::set_identity_ldap(&mut new_cfg, cfg.ldap_server_config.clone());
    opa::set_policy_opa_config(&mut new_cfg, &cfg.policy.opa);
    compress::set_compression_config(&mut new_cfg, cfg.compression.clone());

    for (k, args) in cfg.notify.amqp.iter() {
        let _ = notify::set_notify_amqp(&mut new_cfg, k, args.clone()); // Go ignores the returned error
    }
    for (k, args) in cfg.notify.elasticsearch.iter() {
        let _ = notify::set_notify_es(&mut new_cfg, k, args.clone()); // Go ignores the returned error
    }
    for (k, args) in cfg.notify.kafka.iter() {
        let _ = notify::set_notify_kafka(&mut new_cfg, k, args.clone()); // Go ignores the returned error
    }
    for (k, args) in cfg.notify.mqtt.iter() {
        let _ = notify::set_notify_mqtt(&mut new_cfg, k, args.clone()); // Go ignores the returned error
    }
    for (k, args) in cfg.notify.my_sql.iter() {
        notify::set_notify_my_sql(&mut new_cfg, k, args.clone())?;
    }
    for (k, args) in cfg.notify.nats.iter() {
        let _ = notify::set_notify_nats(&mut new_cfg, k, args.clone()); // Go ignores the returned error
    }
    for (k, args) in cfg.notify.nsq.iter() {
        let _ = notify::set_notify_nsq(&mut new_cfg, k, args.clone()); // Go ignores the returned error
    }
    for (k, args) in cfg.notify.postgre_sql.iter() {
        notify::set_notify_postgres(&mut new_cfg, k, args.clone())?;
    }
    for (k, args) in cfg.notify.redis.iter() {
        let _ = notify::set_notify_redis(&mut new_cfg, k, args.clone()); // Go ignores the returned error
    }
    for (k, args) in cfg.notify.webhook.iter() {
        let _ = notify::set_notify_webhook(&mut new_cfg, k, args.clone()); // Go ignores the returned error
    }

    Ok(new_cfg)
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

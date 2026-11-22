//! Items lowered out of `cmd/config_migrate` so that the crates form a DAG (services split, phase A).

use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::ports::object::ObjectLayer;
use crate::cmd::ConfigState;
use crate::cmd::AppState;
use crate::cmd::AuthCtx;
use s3lite_etcd::cmd::ConfigError;
use anyhow::Error;
use std::collections::HashMap;
use anyhow::Result;
use crate::cmd::SYS_CONFIG_FILE;
use s3lite_types::reloc::misc::SYS_CONFIG_PREFIX;
use serde::Serialize;
use crate::cmd::ServerConfigV33;
use crate::cmd::decrypt_data_with;
use crate::cmd::get_config_file;
use crate::cmd::new_server_config;
use s3lite_types::cmd::os_is_not_exist;
use s3lite_types::cmd::os_is_permission;
use crate::cmd::read_config;
use crate::cmd::read_server_config_with;
use crate::cmd::save_server_config_with;
use s3lite_ctx::Ctx;
use std::sync::atomic::Ordering;
use crate::internal::config;
use s3lite_config::internal::config::compress;
use s3lite_idp::internal::config::identity::ldap as xldap;
use s3lite_idp::internal::config::identity::openid;
use s3lite_notify::internal::config::notify;
use s3lite_idp::internal::config::policy::opa;
use s3lite_config::internal::config::storageclass;
use s3lite_notify::internal::event::target;
use crate::internal::logger;
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_config::pkg::quick;
use s3lite_kernel::domain::kernel::pathx;

pub(crate) fn load_with<T: Serialize + serde::de::DeserializeOwned>(cfg: &ConfigState, config_file: &str, data: &mut T) -> Result<()> {
    quick::load_config(config_file, &cfg.etcd_client.read().clone(), data)
}

pub(crate) async fn read_config_without_migrate_with(app: &AppState, ctx: &Ctx, obj_api: &dyn ObjectLayer) -> Result<config::Config> {
    let reader = LegacyConfigReader { app, auth: AuthCtx::of(app), ctx, obj_api };
    let mut old_config = match reader.read().await? {
        LegacyConfig::Current(current) => return Ok(current),
        LegacyConfig::Old(old_config) => old_config,
    };

    if !reader.auth.iam.cred_via_env.load(Ordering::SeqCst) && old_config.credential.is_valid() {
        // Preserve older credential if we do not have
        // root credentials set via environment variable.
        *reader.auth.iam.active_cred.write() = old_config.credential.clone();
    }

    upgrade_to_latest_version(&mut old_config);
    migrate_to_current_config(&old_config)
}

/// A config that was read: already in the current format, or an older one that still has to be migrated.
pub(crate) enum LegacyConfig {
    Current(config::Config),
    Old(Box<ServerConfigV33>),
}

/// Reads the config from the legacy config files or from the backend.
pub(crate) struct LegacyConfigReader<'a> {
    pub app: &'a AppState,
    pub auth: AuthCtx<'a>,
    pub ctx: &'a Ctx,
    pub obj_api: &'a dyn ObjectLayer,
}

impl LegacyConfigReader<'_> {
    pub(crate) async fn read(&self) -> Result<LegacyConfig> {
        // Construct path to config.json for the given bucket.
        let config_file = pathx::join(&[SYS_CONFIG_PREFIX, SYS_CONFIG_FILE]);
        let (old_config, data, err) = self.load_from_legacy_files(&config_file)?;
        if let Some(err) = &err
            && os_is_permission(err)
        {
            logger::info(&format!("Older config found but is not readable {err}, proceeding to read config from other places"), &[]);
        }
        if err.as_ref().is_some_and(|err| os_is_not_exist(err) || os_is_permission(err)) || data.is_empty() {
            return self.read_from_backend(&config_file).await;
        }
        Ok(LegacyConfig::Old(Box::new(old_config)))
    }

    /// The first legacy config file that loads: its config, its data and the error of the last file that was tried.
    pub(crate) fn load_from_legacy_files(&self, config_file: &str) -> Result<(ServerConfigV33, Vec<u8>, Option<Error>)> {
        let config_files: Vec<String> = vec![get_config_file(&self.app.rt), get_config_file(&self.app.rt) + ".deprecated", config_file.to_string()];

        let mut data: Vec<u8> = Vec::new();
        let mut err: Option<Error> = None;
        let mut old_config = ServerConfigV33::default();
        for legacy_file in &config_files {
            err = None;
            let Err(load_err) = load_with(self.auth.cfg, legacy_file, &mut old_config) else {
                data = serde_json::to_vec(&old_config).unwrap_or_default();
                break;
            };
            if !os_is_not_exist(&load_err) && !os_is_permission(&load_err) {
                return Err(load_err);
            }
            err = Some(load_err);
        }
        Ok((old_config, data, err))
    }

    pub(crate) async fn read_from_backend(&self, config_file: &str) -> Result<LegacyConfig> {
        let data = match read_config(&GLOBAL_CONTEXT, &self.obj_api, config_file).await {
            Ok(data) => data,
            // when config.json is not found, then we freshly initialize.
            Err(err) if s3lite_errkit::has(&err, &ConfigError::NotFound) => return self.fresh_config().await,
            Err(err) => return Err(err),
        };

        let data = decrypt_data_with(&self.auth, self.ctx, &data, config_file).await?;

        if let Ok(current) = read_server_config_with(self.app, &GLOBAL_CONTEXT, self.obj_api, &data).await {
            return Ok(LegacyConfig::Current(current));
        }

        // Read older `.minio.sys/config/config.json`, if not
        // possible just fail.
        // Go's encoding/json reads `null` into a map/slice/pointer as its zero value (old releases wrote nil
        // maps as null); serde would reject it, so drop the nulls before decoding.
        let parsed = serde_json::from_slice::<serde_json::Value>(&data).and_then(|mut json| {
            strip_json_nulls(&mut json);
            serde_json::from_value::<ServerConfigV33>(json)
        });
        match parsed {
            Ok(old_config) => Ok(LegacyConfig::Old(Box::new(old_config))),
            // Unable to parse old JSON simply re-initialize a new one.
            Err(_) => self.fresh_config().await,
        }
    }

    /// Initializes and saves a fresh server config.
    pub(crate) async fn fresh_config(&self) -> Result<LegacyConfig> {
        let fresh = new_server_config();
        save_server_config_with(&self.auth.cfg, self.ctx, self.obj_api, &fresh).await?;
        Ok(LegacyConfig::Current(fresh))
    }
}

/// Init compression config. For future migration, Compression config needs to be copied over from previous version.
pub(crate) fn upgrade_to_latest_version(old_config: &mut ServerConfigV33) {
    match old_config.version.as_str() {
        "29" => {
            // V29 -> V30
            old_config.compression.enabled = false;
            old_config.compression.extensions = compress::DEFAULT_EXTENSIONS.split(config::VALUE_SEPARATOR).map(std::string::ToString::to_string).collect();
            old_config.compression.mime_types = compress::DEFAULT_MIME_TYPES.split(config::VALUE_SEPARATOR).map(std::string::ToString::to_string).collect();
        }
        "30" => {
            // V30 -> V31
            old_config.open_id = openid::Config::default();
            old_config.policy.opa = opa::Args { url: Some(xnet::URL::default()), auth_token: String::new(), ..Default::default() };
        }
        "31" => {
            // V31 -> V32
            old_config.notify.nsq = HashMap::new();
            old_config.notify.nsq.insert("1".to_string(), target::NSQArgs::default());
        }
        _ => {}
    }

    // Move to latest.
    old_config.version = "33".to_string();
}

/// Copies the settings of an old config into a new server config.
pub(crate) fn migrate_to_current_config(old_config: &ServerConfigV33) -> Result<config::Config> {
    let mut current = new_server_config();

    config::set_region(&mut current, &old_config.region);
    storageclass::set_storage_class(&mut current, &old_config.storage_class);

    for (name, logger_args) in &old_config.logger.http {
        logger::set_logger_http(&mut current, name, logger_args.clone());
    }
    for (name, audit_args) in &old_config.logger.audit_webhook {
        logger::set_logger_http_audit(&mut current, name, audit_args.clone());
    }

    xldap::set_identity_ldap(&mut current, old_config.ldap_server_config.clone());
    opa::set_policy_opa_config(&mut current, &old_config.policy.opa);
    compress::set_compression_config(&mut current, old_config.compression.clone());

    migrate_notify_queues(old_config, &mut current)?;
    migrate_notify_services(old_config, &mut current)?;
    Ok(current)
}

/// Go ignores the returned error of every notify target kind but MySQL and PostgreSQL.
pub(crate) fn migrate_notify_queues(old_config: &ServerConfigV33, current: &mut config::Config) -> Result<()> {
    let notify_targets = &old_config.notify;
    for (name, args) in &notify_targets.amqp {
        let _ = notify::set_notify_amqp(current, name, args.clone());
    }
    for (name, args) in &notify_targets.elasticsearch {
        let _ = notify::set_notify_es(current, name, args.clone());
    }
    for (name, args) in &notify_targets.kafka {
        let _ = notify::set_notify_kafka(current, name, args.clone());
    }
    for (name, args) in &notify_targets.mqtt {
        let _ = notify::set_notify_mqtt(current, name, args.clone());
    }
    for (name, args) in &notify_targets.my_sql {
        notify::set_notify_my_sql(current, name, args.clone())?;
    }
    Ok(())
}

pub(crate) fn migrate_notify_services(old_config: &ServerConfigV33, current: &mut config::Config) -> Result<()> {
    let notify_targets = &old_config.notify;
    for (name, args) in &notify_targets.nats {
        let _ = notify::set_notify_nats(current, name, args.clone());
    }
    for (name, args) in &notify_targets.nsq {
        let _ = notify::set_notify_nsq(current, name, args.clone());
    }
    for (name, args) in &notify_targets.postgre_sql {
        notify::set_notify_postgres(current, name, args.clone())?;
    }
    for (name, args) in &notify_targets.redis {
        let _ = notify::set_notify_redis(current, name, args.clone());
    }
    for (name, args) in &notify_targets.webhook {
        let _ = notify::set_notify_webhook(current, name, args.clone());
    }
    Ok(())
}

/// strip_json_nulls removes every `null` object member (recursively): encoding/json treats them as no-ops.
pub fn strip_json_nulls(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(members) => {
            members.retain(|_, member| !member.is_null());
            for member in members.values_mut() {
                strip_json_nulls(member);
            }
        }
        serde_json::Value::Array(elements) => {
            for element in elements.iter_mut() {
                strip_json_nulls(element);
            }
        }
        _ => {}
    }
}

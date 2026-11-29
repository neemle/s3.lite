use crate::cmd::{HostPorts, ObjectLayer};
use s3lite_idp::internal::config::identity::ldap as xldap;
use s3lite_idp::internal::config::identity::plugin as idplugin;
use s3lite_idp::internal::config::identity::tls as xtls;
use s3lite_idp::internal::config::policy::plugin as polplugin;
use std::collections::HashMap;
use crate::internal::{config, logger};
use s3lite_config::internal::config::{api, batch, compress, drive, heal, ilm, scanner, storageclass};
use s3lite_etcd::internal::config::etcd;
use s3lite_idp::internal::config::identity::openid;
use s3lite_notify::internal::config::notify;
use s3lite_idp::internal::config::policy::opa;
use crate::cmd::{
    AppState, cfg_http_client,
};
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_kernel::pkg::env;
use crate::config_current::described_keys::described_keys;
use crate::config_current::etcd_connector::{EtcdConnector, LiveEtcdConnector};
use crate::config_current::sub_sys_validator::SubSysValidator;
use crate::config_current::help::Help;

// Go stdlib errors: Is / Join

pub fn init_help(runtime: HostPorts<'_>) {
    config::register_default_kvs(default_kvs(runtime));
    config::register_help_sub_sys(help_by_sub_sys(runtime));

    // save top-level help for deprecated sub-systems in a separate map.
    let deprecated_help_kv_map: HashMap<String, config::HelpKV> = HashMap::from([
        (config::REGION_SUB_SYS.to_string(), help_entry(config::REGION_SUB_SYS, "[DEPRECATED - use `site` instead] label the location of the server", false)),
        (config::POLICY_OPA_SUB_SYS.to_string(), help_entry(config::POLICY_OPA_SUB_SYS, "[DEPRECATED - use `policy_plugin` instead] enable external OPA for policy enforcement", false)),
    ]);

    config::register_help_deprecated_sub_sys(deprecated_help_kv_map);
}

fn default_kvs(runtime: HostPorts<'_>) -> HashMap<String, config::KVS> {
    let mut kvs: HashMap<String, config::KVS> = HashMap::from([
        (config::ETCD_SUB_SYS.to_string(), etcd::DEFAULT_KVS.clone()),
        (config::COMPRESSION_SUB_SYS.to_string(), compress::DEFAULT_KVS.clone()),
        (config::IDENTITY_LDAP_SUB_SYS.to_string(), xldap::DEFAULT_KVS.clone()),
        (config::IDENTITY_OPEN_ID_SUB_SYS.to_string(), openid::DEFAULT_KVS.clone()),
        (config::IDENTITY_TLS_SUB_SYS.to_string(), xtls::DEFAULT_KVS.clone()),
        (config::IDENTITY_PLUGIN_SUB_SYS.to_string(), idplugin::DEFAULT_KVS.clone()),
        (config::POLICY_OPA_SUB_SYS.to_string(), opa::DEFAULT_KVS.clone()),
        (config::POLICY_PLUGIN_SUB_SYS.to_string(), polplugin::DEFAULT_KVS.clone()),
        (config::SITE_SUB_SYS.to_string(), config::DEFAULT_SITE_KVS.clone()),
        (config::REGION_SUB_SYS.to_string(), config::DEFAULT_REGION_KVS.clone()),
        (config::API_SUB_SYS.to_string(), api::DEFAULT_KVS.clone()),
        (config::LOGGER_WEBHOOK_SUB_SYS.to_string(), logger::DEFAULT_LOGGER_WEBHOOK_KVS.clone()),
        (config::AUDIT_WEBHOOK_SUB_SYS.to_string(), logger::DEFAULT_AUDIT_WEBHOOK_KVS.clone()),
        (config::AUDIT_KAFKA_SUB_SYS.to_string(), logger::DEFAULT_AUDIT_KAFKA_KVS.clone()),
        (config::SCANNER_SUB_SYS.to_string(), scanner::DEFAULT_KVS.clone()),
        (config::DRIVE_SUB_SYS.to_string(), drive::DEFAULT_KVS.clone()),
        (config::ILM_SUB_SYS.to_string(), ilm::DEFAULT_KVS.clone()),
        (config::BATCH_SUB_SYS.to_string(), batch::DEFAULT_KVS.clone()),
    ]);
    // maps.Copy(kvs, notify.DefaultNotificationKVS)
    kvs.extend(notify::DEFAULT_NOTIFICATION_KVS.iter().map(|(sub_sys, defaults)| (sub_sys.clone(), defaults.clone())));
    if runtime.node.is_erasure() {
        kvs.insert(config::STORAGE_CLASS_SUB_SYS.to_string(), storageclass::DEFAULT_KVS.clone());
        kvs.insert(config::HEAL_SUB_SYS.to_string(), heal::DEFAULT_KVS.clone());
    }
    kvs
}

fn help_entry(key: &str, description: &str, multiple_targets: bool) -> config::HelpKV {
    config::HelpKV { key: key.to_string(), description: description.to_string(), multiple_targets, ..Default::default() }
}

/// The sub-systems without targets, and OpenID, in the order of the top-level help: key, description, multiple targets.
fn feature_help() -> [(&'static str, &'static str, bool); 11] {
    [
        (config::DRIVE_SUB_SYS, "enable drive specific settings", false),
        (config::SITE_SUB_SYS, "label the server and its location", false),
        (config::API_SUB_SYS, "manage global HTTP API call specific features, such as throttling, authentication types, etc.", false),
        (config::SCANNER_SUB_SYS, "manage namespace scanning for usage calculation, lifecycle, healing and more", false),
        (config::BATCH_SUB_SYS, "manage batch job workers and wait times", false),
        (config::COMPRESSION_SUB_SYS, "enable server side compression of objects", false),
        (config::IDENTITY_OPEN_ID_SUB_SYS, "enable OpenID SSO support", true),
        (config::IDENTITY_LDAP_SUB_SYS, "enable LDAP SSO support", false),
        (config::IDENTITY_TLS_SUB_SYS, "enable X.509 TLS certificate SSO support", false),
        (config::IDENTITY_PLUGIN_SUB_SYS, "enable Identity Plugin via external hook", false),
        (config::POLICY_PLUGIN_SUB_SYS, "enable Access Management Plugin for policy enforcement", false),
    ]
}

/// The log and notification sub-systems, which all have multiple targets: key, description.
fn target_help() -> [(&'static str, &'static str); 13] {
    [
        (config::LOGGER_WEBHOOK_SUB_SYS, "send server logs to webhook endpoints"),
        (config::AUDIT_WEBHOOK_SUB_SYS, "send audit logs to webhook endpoints"),
        (config::AUDIT_KAFKA_SUB_SYS, "send audit logs to kafka endpoints"),
        (config::NOTIFY_WEBHOOK_SUB_SYS, "publish bucket notifications to webhook endpoints"),
        (config::NOTIFY_AMQP_SUB_SYS, "publish bucket notifications to AMQP endpoints"),
        (config::NOTIFY_KAFKA_SUB_SYS, "publish bucket notifications to Kafka endpoints"),
        (config::NOTIFY_MQTT_SUB_SYS, "publish bucket notifications to MQTT endpoints"),
        (config::NOTIFY_NATS_SUB_SYS, "publish bucket notifications to NATS endpoints"),
        (config::NOTIFY_NSQ_SUB_SYS, "publish bucket notifications to NSQ endpoints"),
        (config::NOTIFY_MY_SQL_SUB_SYS, "publish bucket notifications to MySQL databases"),
        (config::NOTIFY_POSTGRES_SUB_SYS, "publish bucket notifications to Postgres databases"),
        (config::NOTIFY_ES_SUB_SYS, "publish bucket notifications to Elasticsearch endpoints"),
        (config::NOTIFY_REDIS_SUB_SYS, "publish bucket notifications to Redis datastores"),
    ]
}

/// The top-level help: one line for each sub-system.
fn top_level_help(runtime: HostPorts<'_>) -> config::HelpKVS {
    // Captures help for each sub-system
    let mut entries: Vec<config::HelpKV> = feature_help().into_iter().map(|(key, description, multiple_targets)| help_entry(key, description, multiple_targets)).collect();
    entries.extend(target_help().into_iter().map(|(key, description)| help_entry(key, description, true)));
    entries.push(help_entry(config::ETCD_SUB_SYS, "persist IAM assets externally to etcd", false));
    entries.push(config::HelpKV { optional: true, ..help_entry(config::ILM_SUB_SYS, "manage ILM settings for expiration and transition workers", false) });
    if runtime.node.is_erasure() {
        entries.push(help_entry(config::STORAGE_CLASS_SUB_SYS, "define object level redundancy", false));
        entries.push(help_entry(config::HEAL_SUB_SYS, "manage object healing frequency and bitrot verification checks", false));
    }
    config::HelpKVS(entries)
}

fn help_by_sub_sys(runtime: HostPorts<'_>) -> HashMap<String, config::HelpKVS> {
    let mut help_map: HashMap<String, config::HelpKVS> = feature_sub_sys_help();
    help_map.extend(target_sub_sys_help());
    help_map.insert(String::new(), top_level_help(runtime)); // Help for all sub-systems.
    help_map
}

/// The detailed help of the sub-systems without targets.
fn feature_sub_sys_help() -> HashMap<String, config::HelpKVS> {
    HashMap::from([
        (config::SITE_SUB_SYS.to_string(), config::SITE_HELP.clone()),
        (config::REGION_SUB_SYS.to_string(), config::REGION_HELP.clone()),
        (config::API_SUB_SYS.to_string(), api::HELP.clone()),
        (config::STORAGE_CLASS_SUB_SYS.to_string(), storageclass::HELP.clone()),
        (config::ETCD_SUB_SYS.to_string(), etcd::HELP.clone()),
        (config::COMPRESSION_SUB_SYS.to_string(), compress::HELP.clone()),
        (config::HEAL_SUB_SYS.to_string(), heal::HELP.clone()),
        (config::BATCH_SUB_SYS.to_string(), batch::HELP.clone()),
        (config::SCANNER_SUB_SYS.to_string(), scanner::HELP.clone()),
        (config::IDENTITY_OPEN_ID_SUB_SYS.to_string(), openid::HELP.clone()),
        (config::IDENTITY_LDAP_SUB_SYS.to_string(), xldap::HELP.clone()),
        (config::IDENTITY_TLS_SUB_SYS.to_string(), xtls::HELP.clone()),
        (config::IDENTITY_PLUGIN_SUB_SYS.to_string(), idplugin::HELP.clone()),
        (config::POLICY_OPA_SUB_SYS.to_string(), opa::HELP.clone()),
        (config::POLICY_PLUGIN_SUB_SYS.to_string(), polplugin::HELP.clone()),
        (config::DRIVE_SUB_SYS.to_string(), drive::HELP_DRIVE.clone()),
        (config::ILM_SUB_SYS.to_string(), ilm::HELP.clone()),
    ])
}

/// The detailed help of the log and notification sub-systems.
fn target_sub_sys_help() -> HashMap<String, config::HelpKVS> {
    HashMap::from([
        (config::LOGGER_WEBHOOK_SUB_SYS.to_string(), logger::HELP.clone()),
        (config::AUDIT_WEBHOOK_SUB_SYS.to_string(), logger::HELP_WEBHOOK.clone()),
        (config::AUDIT_KAFKA_SUB_SYS.to_string(), logger::HELP_KAFKA.clone()),
        (config::NOTIFY_AMQP_SUB_SYS.to_string(), notify::HELP_AMQP.clone()),
        (config::NOTIFY_KAFKA_SUB_SYS.to_string(), notify::HELP_KAFKA.clone()),
        (config::NOTIFY_MQTT_SUB_SYS.to_string(), notify::HELP_MQTT.clone()),
        (config::NOTIFY_NATS_SUB_SYS.to_string(), notify::HELP_NATS.clone()),
        (config::NOTIFY_NSQ_SUB_SYS.to_string(), notify::HELP_NSQ.clone()),
        (config::NOTIFY_MY_SQL_SUB_SYS.to_string(), notify::HELP_MY_SQL.clone()),
        (config::NOTIFY_POSTGRES_SUB_SYS.to_string(), notify::HELP_POSTGRES.clone()),
        (config::NOTIFY_REDIS_SUB_SYS.to_string(), notify::HELP_REDIS.clone()),
        (config::NOTIFY_WEBHOOK_SUB_SYS.to_string(), notify::HELP_WEBHOOK.clone()),
        (config::NOTIFY_ES_SUB_SYS.to_string(), notify::HELP_ES.clone()),
    ])
}

pub async fn validate_sub_sys_config(app: &AppState, ctx: &Ctx, config: &config::Config, sub_sys: &str, obj_api: Option<&dyn ObjectLayer>) -> Result<()> {
    validate_sub_sys_config_with(app, ctx, config, sub_sys, obj_api, &LiveEtcdConnector).await
}

pub(crate) async fn validate_sub_sys_config_with(
    app: &AppState,
    ctx: &Ctx,
    config: &config::Config,
    sub_sys: &str,
    obj_api: Option<&dyn ObjectLayer>,
    etcd: &dyn EtcdConnector,
) -> Result<()> {
    let validator = SubSysValidator { host: app.host_ports(), app, config, obj_api };
    if !validator.validate_lookup(sub_sys)? {
        match sub_sys {
            config::STORAGE_CLASS_SUB_SYS => validator.validate_storage_class()?,
            config::ETCD_SUB_SYS => validator.validate_etcd(etcd).await?,
            config::IDENTITY_OPEN_ID_SUB_SYS => validator.validate_open_id().await?,
            config::IDENTITY_LDAP_SUB_SYS => validator.validate_ldap()?,
            config::IDENTITY_PLUGIN_SUB_SYS => validator.validate_identity_plugin().await?,
            // In case legacy OPA config is being set, we treat it as if the AuthZPlugin is being set.
            config::POLICY_OPA_SUB_SYS | config::POLICY_PLUGIN_SUB_SYS => validator.validate_policy().await?,
            _ if config::LOGGER_SUB_SYSTEMS.includes(sub_sys) => {
                logger::validate_sub_sys_config(ctx, config, sub_sys)?;
            }
            _ => {}
        }
    }

    if config::NOTIFY_SUB_SYSTEMS.includes(sub_sys) {
        let ctx_targets = ctx.value::<config::TargetsFromConfig>().map(|targets| targets.0);
        notify::test_sub_sys_notification_targets(&ctx.to_token(), ctx_targets, config, sub_sys, cfg_http_client(app.host_ports())).await?;
    }

    Ok(())
}

pub async fn validate_config(app: &AppState, ctx: &Ctx, config: &config::Config, sub_sys: &str) -> Result<()> {
    let obj_api = app.infra.object_layer();

    // We must have a global lock for this so nobody else modifies env while we do.
    let _unlock = env::lock_set_env();

    // Disable merging env values with config for validation.
    env::set_env_off();

    // Enable env values to validate KMS.
    scopeguard::defer! { env::set_env_on(); }
    if !sub_sys.is_empty() {
        return validate_sub_sys_config(app, ctx, config, sub_sys, obj_api.as_deref()).await;
    }

    // No sub-system passed. Validate all of them.
    for each_sub_sys in config::SUB_SYSTEMS.to_slice() {
        validate_sub_sys_config(app, ctx, config, &each_sub_sys, obj_api.as_deref()).await?;
    }

    Ok(())
}

fn help_lookup(help: &config::HelpKVS, key: &str) -> Option<config::HelpKV> {
    let (found, ok) = help.lookup(key);
    if ok { Some(found) } else { None }
}

/// GetHelp - returns help for sub-sys, a key for a sub-system or all the help.
pub fn get_help(sub_sys: &str, key: &str, env_only: bool) -> Result<Help> {
    if sub_sys.is_empty() {
        return Ok(Help { keys_help: config::HELP_SUB_SYS_MAP.read().get(sub_sys).cloned().unwrap_or_default(), ..Default::default() });
    }
    let sub_sys = sub_sys.split_once(config::SUB_SYSTEM_SEPARATOR).map_or(sub_sys, |(head, _)| head);

    let unknown_sub_system = || config::errorf(&format!("unknown sub-system {sub_sys}"));
    let top_level_help = help_lookup(&config::HELP_SUB_SYS_MAP.read().get("").cloned().unwrap_or_default(), sub_sys).or_else(|| config::HELP_DEPRECATED_SUB_SYS_MAP.read().get(sub_sys).cloned());
    let sub_sys_help = top_level_help.ok_or_else(unknown_sub_system)?;

    // (every sub-system with a top-level entry has its keys registered)
    let mut keys_help = config::HELP_SUB_SYS_MAP.read().get(sub_sys).cloned().unwrap_or_default();
    if !key.is_empty() {
        let Some(value) = help_lookup(&keys_help, key) else {
            return Err(config::errorf(&format!("unknown key {key} for sub-system {sub_sys}")));
        };
        keys_help = config::HelpKVS(vec![value]);
    }

    Ok(Help {
        sub_sys: sub_sys.to_string(),
        description: sub_sys_help.description.clone(),
        multiple_targets: sub_sys_help.multiple_targets,
        keys_help: described_keys(sub_sys, &keys_help, sub_sys_help.multiple_targets, env_only),
    })
}

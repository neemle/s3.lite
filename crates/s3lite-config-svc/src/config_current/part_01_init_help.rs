use s3lite_host_ports::host::HostPorts;
use s3lite_service_core::cmd::runtime;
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
use std::collections::HashMap;
use crate::internal::config;
use s3lite_config::internal::config::api;
use s3lite_config::internal::config::batch;
use s3lite_config::internal::config::compress;
use s3lite_config::internal::config::drive;
use s3lite_etcd::internal::config::etcd;
use s3lite_config::internal::config::heal;
use s3lite_idp::internal::config::identity::ldap as xldap;
use s3lite_idp::internal::config::identity::openid;
use s3lite_idp::internal::config::identity::plugin as idplugin;
use s3lite_idp::internal::config::identity::tls as xtls;
use s3lite_config::internal::config::ilm;
use s3lite_notify::internal::config::notify;
use s3lite_idp::internal::config::policy::opa;
use s3lite_idp::internal::config::policy::plugin as polplugin;
use s3lite_config::internal::config::scanner;
use s3lite_config::internal::config::storageclass;
use crate::internal::logger;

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

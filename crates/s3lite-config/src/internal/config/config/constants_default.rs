use crate::internal::config::help::{HelpKV, HelpKVS};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::LazyLock;
use parking_lot::RwLock;
use crate::consts;
use s3lite_s3client::set;
use crate::internal::config::constants::{ENV_REGION, ENV_REGION_NAME, ENV_SITE_NAME, ENV_SITE_REGION};
use crate::prelude::Result;
use std::io::{BufRead, Read};
use crate::pkg::env;
use crate::internal::config::config::kv::KV;
use crate::internal::config::config::kvs::KVS;
use crate::internal::config::config::name_pattern::NamePattern;

// Default keys
pub const DEFAULT: &str = consts::DEFAULT;

pub const ENABLE: &str = consts::ENABLE_KEY;

pub const COMMENT: &str = consts::COMMENT_KEY;

pub const ENV_SEPARATOR: &str = "=";

// Enable values
pub const ENABLE_ON: &str = consts::ENABLE_ON;

pub const ENABLE_OFF: &str = consts::ENABLE_OFF;

pub(crate) const REGION_KEY: &str = "region";

pub(crate) const NAME_KEY: &str = "name";

pub(crate) const REGION_NAME: &str = "name";

// Top level config constants.
pub const POLICY_OPA_SUB_SYS: &str = consts::POLICY_OPA_SUB_SYS;

pub const POLICY_PLUGIN_SUB_SYS: &str = consts::POLICY_PLUGIN_SUB_SYS;

pub const IDENTITY_OPEN_ID_SUB_SYS: &str = consts::IDENTITY_OPEN_ID_SUB_SYS;

pub const IDENTITY_LDAP_SUB_SYS: &str = consts::IDENTITY_LDAP_SUB_SYS;

pub const IDENTITY_TLS_SUB_SYS: &str = consts::IDENTITY_TLS_SUB_SYS;

pub const IDENTITY_PLUGIN_SUB_SYS: &str = consts::IDENTITY_PLUGIN_SUB_SYS;

pub const SITE_SUB_SYS: &str = consts::SITE_SUB_SYS;

pub const REGION_SUB_SYS: &str = consts::REGION_SUB_SYS;

pub const ETCD_SUB_SYS: &str = consts::ETCD_SUB_SYS;

pub const STORAGE_CLASS_SUB_SYS: &str = consts::STORAGE_CLASS_SUB_SYS;

pub const API_SUB_SYS: &str = consts::API_SUB_SYS;

pub const COMPRESSION_SUB_SYS: &str = consts::COMPRESSION_SUB_SYS;

pub const LOGGER_WEBHOOK_SUB_SYS: &str = consts::LOGGER_WEBHOOK_SUB_SYS;

pub const AUDIT_WEBHOOK_SUB_SYS: &str = consts::AUDIT_WEBHOOK_SUB_SYS;

pub const AUDIT_KAFKA_SUB_SYS: &str = consts::AUDIT_KAFKA_SUB_SYS;

pub const HEAL_SUB_SYS: &str = consts::HEAL_SUB_SYS;

pub const SCANNER_SUB_SYS: &str = consts::SCANNER_SUB_SYS;

pub(crate) const CRAWLER_SUB_SYS: &str = consts::CRAWLER_SUB_SYS;

pub const DRIVE_SUB_SYS: &str = consts::DRIVE_SUB_SYS;

pub const BATCH_SUB_SYS: &str = consts::BATCH_SUB_SYS;

pub const ILM_SUB_SYS: &str = consts::ILM_SUBSYS;

// Add new constants here (similar to above) if you add new fields to config.

// Notification config constants.
pub const NOTIFY_KAFKA_SUB_SYS: &str = consts::NOTIFY_KAFKA_SUB_SYS;

pub const NOTIFY_MQTT_SUB_SYS: &str = consts::NOTIFY_MQTT_SUB_SYS;

pub const NOTIFY_MY_SQL_SUB_SYS: &str = consts::NOTIFY_MY_SQL_SUB_SYS;

pub const NOTIFY_NATS_SUB_SYS: &str = consts::NOTIFY_NATS_SUB_SYS;

pub const NOTIFY_NSQ_SUB_SYS: &str = consts::NOTIFY_NSQ_SUB_SYS;

pub const NOTIFY_ES_SUB_SYS: &str = consts::NOTIFY_ES_SUB_SYS;

pub const NOTIFY_AMQP_SUB_SYS: &str = consts::NOTIFY_AMQP_SUB_SYS;

pub const NOTIFY_POSTGRES_SUB_SYS: &str = consts::NOTIFY_POSTGRES_SUB_SYS;

pub const NOTIFY_REDIS_SUB_SYS: &str = consts::NOTIFY_REDIS_SUB_SYS;

pub const NOTIFY_WEBHOOK_SUB_SYS: &str = consts::NOTIFY_WEBHOOK_SUB_SYS;

// Add new constants here (similar to above) if you add new fields to config.

/// NotifySubSystems - all notification sub-systems
pub static NOTIFY_SUB_SYSTEMS: LazyLock<set::StringSet> = LazyLock::new(|| {
    set::create_string_set(vec![
        NOTIFY_KAFKA_SUB_SYS.to_string(),
        NOTIFY_MQTT_SUB_SYS.to_string(),
        NOTIFY_MY_SQL_SUB_SYS.to_string(),
        NOTIFY_NATS_SUB_SYS.to_string(),
        NOTIFY_NSQ_SUB_SYS.to_string(),
        NOTIFY_ES_SUB_SYS.to_string(),
        NOTIFY_AMQP_SUB_SYS.to_string(),
        NOTIFY_POSTGRES_SUB_SYS.to_string(),
        NOTIFY_REDIS_SUB_SYS.to_string(),
        NOTIFY_WEBHOOK_SUB_SYS.to_string(),
    ])
});

/// LoggerSubSystems - all sub-systems related to logger
pub static LOGGER_SUB_SYSTEMS: LazyLock<set::StringSet> = LazyLock::new(|| {
    set::create_string_set(vec![
        LOGGER_WEBHOOK_SUB_SYS.to_string(),
        AUDIT_WEBHOOK_SUB_SYS.to_string(),
        AUDIT_KAFKA_SUB_SYS.to_string(),
    ])
});

/// SubSystems - all supported sub-systems
pub static SUB_SYSTEMS: LazyLock<set::StringSet> = LazyLock::new(|| set::create_string_set(consts::SUB_SYSTEMS.to_slice()));

/// SubSystemsDynamic - all sub-systems that have dynamic config.
pub static SUB_SYSTEMS_DYNAMIC: LazyLock<set::StringSet> = LazyLock::new(|| {
    set::create_string_set(vec![
        API_SUB_SYS.to_string(),
        COMPRESSION_SUB_SYS.to_string(),
        SCANNER_SUB_SYS.to_string(),
        HEAL_SUB_SYS.to_string(),
        DRIVE_SUB_SYS.to_string(),
        LOGGER_WEBHOOK_SUB_SYS.to_string(),
        AUDIT_WEBHOOK_SUB_SYS.to_string(),
        AUDIT_KAFKA_SUB_SYS.to_string(),
        STORAGE_CLASS_SUB_SYS.to_string(),
        ILM_SUB_SYS.to_string(),
        BATCH_SUB_SYS.to_string(),
    ])
});

/// SubSystemsSingleTargets - subsystems which only support single target.
pub static SUB_SYSTEMS_SINGLE_TARGETS: LazyLock<set::StringSet> = LazyLock::new(|| {
    set::create_string_set(vec![
        SITE_SUB_SYS.to_string(),
        REGION_SUB_SYS.to_string(),
        ETCD_SUB_SYS.to_string(),
        API_SUB_SYS.to_string(),
        STORAGE_CLASS_SUB_SYS.to_string(),
        COMPRESSION_SUB_SYS.to_string(),
        POLICY_OPA_SUB_SYS.to_string(),
        POLICY_PLUGIN_SUB_SYS.to_string(),
        IDENTITY_LDAP_SUB_SYS.to_string(),
        IDENTITY_TLS_SUB_SYS.to_string(),
        IDENTITY_PLUGIN_SUB_SYS.to_string(),
        HEAL_SUB_SYS.to_string(),
        SCANNER_SUB_SYS.to_string(),
        DRIVE_SUB_SYS.to_string(),
        ILM_SUB_SYS.to_string(),
        BATCH_SUB_SYS.to_string(),
    ])
});

// Constant separators
pub const SUB_SYSTEM_SEPARATOR: &str = consts::SUB_SYSTEM_SEPARATOR;

pub const KV_SEPARATOR: &str = consts::KV_SEPARATOR;

pub const KV_SPACE_SEPARATOR: &str = consts::KV_SPACE_SEPARATOR;

pub(crate) const KV_COMMENT: &str = consts::KV_COMMENT;

pub const KV_NEWLINE: &str = consts::KV_NEWLINE;

pub(crate) const KV_DOUBLE_QUOTE: &str = consts::KV_DOUBLE_QUOTE;

// Env prefix used for all envs in s3.lite
pub const ENV_PREFIX: &str = consts::ENV_PREFIX;

pub const ENV_WORD_DELIMITER: &str = consts::ENV_WORD_DELIMITER;

/// DefaultKVS - default kvs for all sub-systems
pub static DEFAULT_KVS: LazyLock<RwLock<HashMap<String, KVS>>> = LazyLock::new(|| RwLock::new(HashMap::new()));

/// HelpSubSysMap - help for all individual KVS for each sub-systems
/// also carries a special empty sub-system which dumps
/// help for each sub-system key.
pub static HELP_SUB_SYS_MAP: LazyLock<RwLock<HashMap<String, HelpKVS>>> = LazyLock::new(|| RwLock::new(HashMap::new()));

/// HelpDeprecatedSubSysMap - help for all deprecated sub-systems, that may be
/// removed in the future.
pub static HELP_DEPRECATED_SUB_SYS_MAP: LazyLock<RwLock<HashMap<String, HelpKV>>> = LazyLock::new(|| RwLock::new(HashMap::new()));

pub(super) static EMPTY_KVS: KVS = KVS(Vec::new());

pub(super) static EMPTY_SUBSYS: std::sync::LazyLock<HashMap<String, KVS>> = std::sync::LazyLock::new(HashMap::new);

// Default KV configs for site and region
pub static DEFAULT_SITE_KVS: LazyLock<KVS> = LazyLock::new(|| {
    KVS(vec![
        KV {
            key: NAME_KEY.to_string(),
            value: String::new(),
            ..Default::default()
        },
        KV {
            key: REGION_KEY.to_string(),
            value: String::new(),
            ..Default::default()
        },
    ])
});

pub static DEFAULT_REGION_KVS: LazyLock<KVS> = LazyLock::new(|| {
    KVS(vec![
        KV {
            key: REGION_NAME.to_string(),
            value: String::new(),
            ..Default::default()
        },
    ])
});

/// A region starts with a letter and goes on with letters, digits, '-' and '_'.
pub(super) const VALID_REGION: NamePattern = NamePattern {
    first: |character| character.is_ascii_alphabetic(),
    rest: |character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'),
};

/// A site name allows lowercase letters, digits and '-', starts with
/// letter. At least 2 characters long.
pub(super) const VALID_SITE_NAME: NamePattern = NamePattern {
    first: |character| character.is_ascii_lowercase(),
    rest: |character| character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-',
};

/// Carries all the renamed sub-systems from their
/// previously known names
pub static RENAMED_SUBSYS: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let mut renamed = HashMap::new();
    renamed.insert(CRAWLER_SUB_SYS.to_string(), SCANNER_SUB_SYS.to_string());
    // Add future sub-system renames
    renamed
});

// deprecated keys
pub(crate) const API_REPLICATION_WORKERS: &str = "replication_workers";

pub(crate) const API_REPLICATION_FAILED_WORKERS: &str = "replication_failed_workers";

/// map of subsystem to deleted keys
pub static DELETED_SUB_SYS_KEYS: LazyLock<HashMap<String, Vec<String>>> = LazyLock::new(|| {
    let mut deleted_keys = HashMap::new();
    deleted_keys.insert(API_SUB_SYS.to_string(), vec![API_REPLICATION_WORKERS.to_string(), API_REPLICATION_FAILED_WORKERS.to_string()]);
    // Add future sub-system deleted keys
    deleted_keys
});

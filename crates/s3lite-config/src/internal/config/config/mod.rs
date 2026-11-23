//! PORT OF go-src/internal/config/config.go (1490 lines)

#![warn(unused_must_use)]

mod error_config;
mod err_config_generic;
mod err_config_not_found;
mod register_kvs;
mod keys_env;
mod constants_default;
mod constants_resolvable;
mod kv;
mod kvs;
mod config;
mod config_get;
mod targets_from_config;
mod site;
mod name_pattern;
mod merge_tables;
mod value_source;
mod param_key;
mod kv_src;
mod env_pair;
mod subsys_info;

pub use error_config::ErrorConfig;
pub use err_config_generic::ErrConfigGeneric;
pub use err_config_not_found::ErrConfigNotFound;
pub use register_kvs::{
    check_valid_keys, error, errorf, invalid_key_names, lookup_site, merge, new,
    parse_config_target_id, register_default_kvs, register_help_deprecated_sub_sys,
    register_help_sub_sys,
};
pub use keys_env::{get_env_var_name, get_sub_sys, kv_fields};
pub use constants_default::{
    API_SUB_SYS, AUDIT_KAFKA_SUB_SYS, AUDIT_WEBHOOK_SUB_SYS, BATCH_SUB_SYS, COMMENT,
    COMPRESSION_SUB_SYS, DEFAULT, DEFAULT_KVS, DEFAULT_REGION_KVS, DEFAULT_SITE_KVS,
    DELETED_SUB_SYS_KEYS, DRIVE_SUB_SYS, ENABLE, ENABLE_OFF, ENABLE_ON, ENV_PREFIX, ENV_SEPARATOR,
    ENV_WORD_DELIMITER, ETCD_SUB_SYS, HEAL_SUB_SYS, HELP_DEPRECATED_SUB_SYS_MAP, HELP_SUB_SYS_MAP,
    IDENTITY_LDAP_SUB_SYS, IDENTITY_OPEN_ID_SUB_SYS, IDENTITY_PLUGIN_SUB_SYS,
    IDENTITY_TLS_SUB_SYS, ILM_SUB_SYS, KV_NEWLINE, KV_SEPARATOR, KV_SPACE_SEPARATOR,
    LOGGER_SUB_SYSTEMS, LOGGER_WEBHOOK_SUB_SYS, NOTIFY_AMQP_SUB_SYS, NOTIFY_ES_SUB_SYS,
    NOTIFY_KAFKA_SUB_SYS, NOTIFY_MQTT_SUB_SYS, NOTIFY_MY_SQL_SUB_SYS, NOTIFY_NATS_SUB_SYS,
    NOTIFY_NSQ_SUB_SYS, NOTIFY_POSTGRES_SUB_SYS, NOTIFY_REDIS_SUB_SYS, NOTIFY_SUB_SYSTEMS,
    NOTIFY_WEBHOOK_SUB_SYS, POLICY_OPA_SUB_SYS, POLICY_PLUGIN_SUB_SYS, REGION_SUB_SYS,
    RENAMED_SUBSYS, SCANNER_SUB_SYS, SITE_SUB_SYS, STORAGE_CLASS_SUB_SYS, SUB_SYSTEMS,
    SUB_SYSTEMS_DYNAMIC, SUB_SYSTEMS_SINGLE_TARGETS, SUB_SYSTEM_SEPARATOR,
};
pub(crate) use constants_default::{
    API_REPLICATION_FAILED_WORKERS, API_REPLICATION_WORKERS, CRAWLER_SUB_SYS, KV_COMMENT,
    KV_DOUBLE_QUOTE, NAME_KEY, REGION_KEY, REGION_NAME,
};
pub use constants_resolvable::{
    RESOLVABLE_SUBSYSTEMS, VALUE_SOURCE_ABSENT, VALUE_SOURCE_CFG, VALUE_SOURCE_DEF,
    VALUE_SOURCE_ENV,
};
pub use kv::KV;
pub use kvs::KVS;
pub use config::Config;
pub use targets_from_config::TargetsFromConfig;
pub use site::Site;
pub use value_source::ValueSource;
pub use kv_src::KVSrc;
pub use env_pair::EnvPair;
pub use subsys_info::SubsysInfo;

use register_kvs::{add_missing_keys, fill_defaults, redact_key, sub_sys_defaults};
use keys_env::{apply_set_kvs, check_required_keys, check_unknown_env_vars, default_param_value, del_keys_from, env_target_prefixes, is_secret_param, parse_set_fields};
use constants_default::{EMPTY_KVS, EMPTY_SUBSYS, VALID_REGION, VALID_SITE_NAME};
use name_pattern::{NamePattern};
use merge_tables::{MergeTables};
use param_key::{ParamKey};

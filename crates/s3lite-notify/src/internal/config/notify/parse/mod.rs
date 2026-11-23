//! PORT OF go-src/internal/config/notify/parse.go (1848 lines)

#![warn(unused_must_use)]

// Defines `$name(id, args)`: the target constructor when the cargo feature is on, the "disabled" error otherwise.
macro_rules! target_factory {
    ($name:ident, $feature:literal, $args:ty, $ctor:ident) => {
        #[cfg(feature = $feature)]
        fn $name(id: &str, args: $args) -> Result<DynTarget> {
            target::$ctor(id, args, Arc::new(log_once_if)).map(|target| target as DynTarget)
        }
        #[cfg(not(feature = $feature))]
        fn $name(id: &str, _args: $args) -> Result<DynTarget> {
            Err(targetKindDisabled($feature, id))
        }
    };
}

// Go's notification targets satisfy event.Target structurally; in Rust the inherent methods are
// exposed through the trait here. (RedisTarget / WebhookTarget still have `&mut self` methods.)
macro_rules! impl_event_target {
    ($($t:ty),* $(,)?) => {$(
        impl event::Target for $t {
            fn id(&self) -> event::TargetID { <$t>::id(self) }
            fn is_active(&self) -> Result<bool> { <$t>::is_active(self) }
            fn save(&self, event: event::Event) -> Result<()> { <$t>::save(self, event) }
            fn send_from_store(&self, key: crate::internal::store::Key) -> Result<()> { <$t>::send_from_store(self, key) }
            fn close(&self) -> Result<()> { <$t>::close(self) }
            fn store(&self) -> Option<&dyn crate::internal::store::Store<event::Event>> { <$t>::store(self) }
        }
    )*};
}

mod targets_kafka;
mod args_notify;
mod amqp_args;
mod constants;
mod target_env;
mod dyn_target;

pub use targets_kafka::{
    check_targets_state, check_valid_notification_keys_for_sub_sys, fetch_enabled_targets,
    fetch_sub_sys_targets, log_once_if, test_sub_sys_notification_targets,
};
pub(crate) use targets_kafka::{err_targets_offline, get_notify_kafka, get_notify_mqtt};
pub(crate) use args_notify::{
    get_notify_es, get_notify_my_sql, get_notify_nats, get_notify_nsq, get_notify_postgres,
    get_notify_redis,
};
pub use args_notify::{get_notify_amqp, get_notify_webhook};
pub(crate) use constants::{
    DEFAULT_AMQPKVS, DEFAULT_ESKVS, DEFAULT_KAFKA_KVS, DEFAULT_MQTTKVS, DEFAULT_MY_SQLKVS,
    DEFAULT_NATSKVS, DEFAULT_NSQKVS, DEFAULT_POSTGRES_KVS, DEFAULT_REDIS_KVS, FORMAT_NAMESPACE,
    LOG_SUBSYS,
};
pub use constants::{DEFAULT_NOTIFICATION_KVS, DEFAULT_WEBHOOK_KVS, LEGACY_NATS_USER_CREDENTIALS_KEY};

use targets_kafka::{collect_targets, k_vp, transport_root_c_as};
use args_notify::{amqp091_parse_uri, mqtt_args_from};
use amqp_args::{amqp_args_from};
use target_env::{TargetEnv};
use dyn_target::{DynTarget};

use crate::pkg::net as xnet;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use s3lite_ctx::Ctx;
use tokio_util::sync::CancellationToken;
use crate::internal::{config, event, logger};
use crate::internal::config::{KV, KVS};
use crate::internal::event::target;
use crate::pkg::env;

target_factory!(new_amqp_target, "amqp", target::AMQPArgs, new_amqp_target);

target_factory!(new_elasticsearch_target, "elasticsearch", target::ElasticsearchArgs, new_elasticsearch_target);

target_factory!(new_kafka_target, "kafka", target::KafkaArgs, new_kafka_target);

target_factory!(new_mqtt_target, "mqtt", target::MQTTArgs, new_mqtt_target);

target_factory!(new_my_sql_target, "mysql", target::MySQLArgs, new_my_sql_target);

target_factory!(new_nats_target, "nats", target::NATSArgs, new_nats_target);

target_factory!(new_nsq_target, "nsq", target::NSQArgs, new_nsq_target);

target_factory!(new_postgre_sql_target, "postgres", target::PostgreSQLArgs, new_postgre_sql_target);

target_factory!(new_redis_target, "redis", target::RedisArgs, new_redis_target);

#[cfg(feature = "amqp")]
impl_event_target!(target::AMQPTarget);

#[cfg(feature = "elasticsearch")]
impl_event_target!(target::ElasticsearchTarget);

#[cfg(feature = "mqtt")]
impl_event_target!(target::MQTTTarget);

#[cfg(feature = "mysql")]
impl_event_target!(target::MySQLTarget);

#[cfg(feature = "nats")]
impl_event_target!(target::NATSTarget);

#[cfg(feature = "nsq")]
impl_event_target!(target::NSQTarget);

#[cfg(feature = "postgres")]
impl_event_target!(target::PostgreSQLTarget);

#[cfg(feature = "redis")]
impl_event_target!(target::RedisTarget);

impl_event_target!(target::WebhookTarget);

#[cfg(feature = "kafka")]
impl_event_target!(target::KafkaTarget);

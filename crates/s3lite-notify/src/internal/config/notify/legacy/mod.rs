//! PORT OF go-src/internal/config/notify/legacy.go (658 lines)

#![warn(unused_must_use)]

mod notify_kvs;
mod notify_kvs_2;
mod legacy_database_target_error;

pub use notify_kvs::{
    set_notify_amqp, set_notify_es, set_notify_kafka, set_notify_postgres, set_notify_redis,
    set_notify_webhook,
};
pub use notify_kvs_2::{set_notify_mqtt, set_notify_my_sql, set_notify_nats, set_notify_nsq};
pub use legacy_database_target_error::LegacyDatabaseTargetError;

use notify_kvs::{check_legacy_database_target, enabled_kv, go_duration_string, insert_target, kv};

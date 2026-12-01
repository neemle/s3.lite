use super::{
    DEFAULT_ESKVS, DEFAULT_POSTGRES_KVS, DEFAULT_REDIS_KVS, DEFAULT_WEBHOOK_KVS, TargetEnv, es_args_from,
    psql_args_from, redis_args_from, webhook_args_from,
};
use crate::internal::config::KVS;
use crate::prelude::Result;

fn require_nonnegative_limit(defaults: &KVS, settings: &[(&str, &str)], read: impl Fn(&TargetEnv<'_>) -> Result<u64>) {
    let mut kvs = defaults.clone();
    for &(key, value) in settings {
        kvs.set(key, value);
    }
    kvs.set("queue_dir", &std::env::temp_dir().to_string_lossy());

    kvs.set("queue_limit", "-1");
    let error = read(&TargetEnv::new("unit-queue-limit", &kvs)).unwrap_err();
    assert!(error.to_string().contains("queue limit cannot be negative"));

    for (setting, expected) in [("0", 0), ("128", 128)] {
        kvs.set("queue_limit", setting);
        assert_eq!(read(&TargetEnv::new("unit-queue-limit", &kvs)).unwrap(), expected);
    }
}

#[test]
fn postgres_rejects_a_negative_queue_limit() {
    require_nonnegative_limit(
        &DEFAULT_POSTGRES_KVS,
        &[
            ("connection_string", "host=postgres.example dbname=events"),
            ("table", "events"),
        ],
        |settings| psql_args_from(settings).map(|args| args.queue_limit),
    );
}

#[test]
fn redis_rejects_a_negative_queue_limit() {
    require_nonnegative_limit(
        &DEFAULT_REDIS_KVS,
        &[("address", "redis.example:6379"), ("key", "events")],
        |settings| redis_args_from(settings).map(|args| args.queue_limit),
    );
}

#[test]
fn webhook_rejects_a_negative_queue_limit() {
    require_nonnegative_limit(
        &DEFAULT_WEBHOOK_KVS,
        &[("endpoint", "https://receiver.example/events")],
        |settings| webhook_args_from(settings, &None).map(|args| args.queue_limit),
    );
}

#[test]
fn elasticsearch_rejects_a_negative_queue_limit() {
    require_nonnegative_limit(
        &DEFAULT_ESKVS,
        &[("url", "https://search.example"), ("index", "events")],
        |settings| es_args_from(settings, &None).map(|args| args.queue_limit),
    );
}

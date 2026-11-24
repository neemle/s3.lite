//! Cargo features: every broker kind has a feature that includes its client. With the feature off, enabling a target of
//! that kind is a configuration error raised when the targets are built; with it on, the same configuration builds (or
//! fails for its own reasons, never because of the feature). Run with `--no-default-features` to see the rejections.
use crate::it_tests::common::clean;
use s3lite_config::internal::config::{self, KVS};
use crate::internal::config::notify;
use std::collections::HashMap;
use tokio_util::sync::CancellationToken;

struct Kind {
    feature: &'static str,
    built: bool,
    subsys: &'static str,
    pairs: Vec<(&'static str, &'static str)>,
}

fn kinds() -> Vec<Kind> {
    vec![
        Kind { feature: "amqp", built: cfg!(feature = "amqp"), subsys: config::NOTIFY_AMQP_SUB_SYS, pairs: vec![("url", "amqp://user:pw@broker.test:5672/")] },
        Kind { feature: "elasticsearch", built: cfg!(feature = "elasticsearch"), subsys: config::NOTIFY_ES_SUB_SYS, pairs: vec![("url", "http://es.test:9200"), ("index", "events")] },
        Kind { feature: "kafka", built: cfg!(feature = "kafka"), subsys: config::NOTIFY_KAFKA_SUB_SYS, pairs: vec![("brokers", "kafka.test:9092"), ("topic", "t")] },
        Kind { feature: "mqtt", built: cfg!(feature = "mqtt"), subsys: config::NOTIFY_MQTT_SUB_SYS, pairs: vec![("broker", "tcp://mqtt.test:1883"), ("topic", "t")] },
        Kind { feature: "mysql", built: cfg!(feature = "mysql"), subsys: config::NOTIFY_MY_SQL_SUB_SYS, pairs: vec![("dsn_string", "user:pw@tcp(db.test:3306)/events"), ("table", "events")] },
        Kind { feature: "nats", built: cfg!(feature = "nats"), subsys: config::NOTIFY_NATS_SUB_SYS, pairs: vec![("address", "nats.test:4222"), ("subject", "s")] },
        Kind { feature: "nsq", built: cfg!(feature = "nsq"), subsys: config::NOTIFY_NSQ_SUB_SYS, pairs: vec![("nsqd_address", "nsqd.test:4150"), ("topic", "t")] },
        Kind { feature: "postgres", built: cfg!(feature = "postgres"), subsys: config::NOTIFY_POSTGRES_SUB_SYS, pairs: vec![("connection_string", "host=db.test dbname=events"), ("table", "events")] },
        Kind { feature: "redis", built: cfg!(feature = "redis"), subsys: config::NOTIFY_REDIS_SUB_SYS, pairs: vec![("address", "redis.test:6379"), ("key", "events")] },
    ]
}

fn enabled(k: &Kind) -> config::Config {
    let mut kvs: KVS = notify::DEFAULT_NOTIFICATION_KVS[k.subsys].clone();
    kvs.set("enable", "on");
    for (key, value) in &k.pairs {
        kvs.set(key, value);
    }
    let mut test_config = config::Config::default();
    let mut map = HashMap::new();
    map.insert("1".to_string(), kvs);
    test_config.insert(k.subsys.to_string(), map);
    test_config
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kind_without_its_client_is_rejected_and_a_kind_with_it_is_not() {
    let _e = clean();
    for k in kinds() {
        let sub_sys_targets = notify::fetch_sub_sys_targets(&CancellationToken::new(), &enabled(&k), k.subsys, None).await;
        let marker = format!("(cargo feature `{}` of s3lite-notify is off)", k.feature);
        match (k.built, sub_sys_targets) {
            (false, Ok(_)) => panic!("{}: built without its client but the target was created", k.feature),
            (false, Err(error)) => {
                let error = error.to_string();
                assert!(error.contains(&marker) && error.contains("notification target `1`"), "{}: {error}", k.feature);
            }
            (true, Ok(ts)) => assert_eq!(ts.len(), 1, "{}", k.feature),
            (true, Err(error)) => assert!(!error.to_string().contains(&marker), "{}: rejected although built: {error}", k.feature),
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_disabled_target_of_a_missing_kind_is_not_an_error() {
    let _e = clean();
    for k in kinds() {
        let mut config = enabled(&k);
        config.get_mut(k.subsys).unwrap().get_mut("1").unwrap().set("enable", "off");
        let ts = notify::fetch_sub_sys_targets(&CancellationToken::new(), &config, k.subsys, None).await.unwrap();
        assert!(ts.is_empty(), "{}", k.feature);
    }
}

#[test]
fn the_configuration_surface_does_not_depend_on_the_features() {
    // Args, defaults, help and the key lists are compiled in every build, so a stored configuration of any kind can
    // always be read, shown and edited, whether or not this build can deliver to it.
    assert_eq!(notify::DEFAULT_NOTIFICATION_KVS.len(), 10);
    for k in kinds() {
        assert!(!notify::DEFAULT_NOTIFICATION_KVS[k.subsys].0.is_empty(), "{}", k.feature);
    }
    assert!(!notify::HELP_AMQP.0.is_empty() && !notify::HELP_KAFKA.0.is_empty() && !notify::HELP_REDIS.0.is_empty());
}

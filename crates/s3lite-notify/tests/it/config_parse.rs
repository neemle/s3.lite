//! The `notify` configuration: defaults, store and environment lookup, key validation, and building the enabled targets.
use crate::common::{clean, dead_addr, server};
use s3lite_config::internal::config::{self, KVS};
use s3lite_notify::internal::config::notify;
use s3lite_notify::internal::event::{target, TargetList};
use std::collections::HashMap;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

fn sub(subsys: &str, name: &str, pairs: &[(&str, &str)]) -> HashMap<String, KVS> {
    let mut kvs = notify::DEFAULT_NOTIFICATION_KVS[subsys].clone();
    for (k, value) in pairs {
        kvs.set(k, value);
    }
    let mut map = HashMap::new();
    map.insert(name.to_string(), kvs);
    map
}

fn cfg(subsys: &str, name: &str, pairs: &[(&str, &str)]) -> config::Config {
    let mut test_config = config::Config::default();
    test_config.insert(subsys.to_string(), sub(subsys, name, pairs));
    test_config
}

fn env_name(base: &str, target: &str) -> String {
    format!("{}{}{}", base, config::DEFAULT, target)
}

/// The environment gate with `(variable-base, target, value)` triples set.
fn env_for(triples: &[(&str, &str, &str)]) -> crate::common::Env {
    let mut env = clean();
    for (base, target, value) in triples {
        env.set(&env_name(base, target), value);
    }
    env
}

fn ids(target_list: &TargetList) -> Vec<String> {
    let mut list_all: Vec<String> = target_list.list_all().iter().map(s3lite_notify::internal::event::TargetID::string).collect();
    list_all.sort();
    list_all
}

#[test]
fn the_default_key_value_sets_cover_every_notify_sub_system() {
    let mut have: Vec<&str> = notify::DEFAULT_NOTIFICATION_KVS.keys().map(std::string::String::as_str).collect();
    have.sort();
    let mut want: Vec<String> = config::NOTIFY_SUB_SYSTEMS.to_slice();
    want.sort();
    assert_eq!(have, want.iter().map(std::string::String::as_str).collect::<Vec<_>>());
    assert_eq!(have.len(), 10);
    for (name, kvs) in notify::DEFAULT_NOTIFICATION_KVS.iter() {
        let (enable, found) = kvs.lookup(config::ENABLE);
        assert!(found && enable == config::ENABLE_OFF, "{name} is off by default");
    }
}

#[test]
fn the_webhook_defaults_list_every_key() {
    let keys: Vec<String> = notify::DEFAULT_WEBHOOK_KVS.0.iter().map(|kv| kv.key.clone()).collect();
    assert_eq!(keys, ["enable", "endpoint", "auth_token", "queue_limit", "queue_dir", "client_cert", "client_key"]);
    assert_eq!(notify::DEFAULT_WEBHOOK_KVS.get_value("queue_limit"), "0");
}

#[test]
fn a_disabled_webhook_yields_nothing_however_it_is_filled() {
    let _e = clean();
    let test_sub = sub("notify_webhook", config::DEFAULT, &[("endpoint", "http://hooks.test/x")]);
    assert!(notify::get_notify_webhook(&test_sub, None).unwrap().is_empty());
}

#[test]
fn a_stored_webhook_becomes_its_arguments() {
    let _e = clean();
    let directory = std::env::temp_dir().to_string_lossy().to_string();
    let test_sub = sub("notify_webhook", "primary", &[("enable", "on"), ("endpoint", "http://hooks.test:8080/x"), ("auth_token", "tok"), ("queue_limit", "42"), ("queue_dir", &directory)]);
    let got = notify::get_notify_webhook(&test_sub, None).unwrap();
    assert_eq!(got.len(), 1);
    let test_got = &got["primary"];
    assert!(test_got.enable);
    assert_eq!((test_got.endpoint.host.as_str(), test_got.endpoint.path.as_str()), ("hooks.test:8080", "/x"));
    assert_eq!((test_got.auth_token.as_str(), test_got.queue_limit, test_got.queue_dir.as_str()), ("tok", 42, directory.as_str()));
}

#[test]
fn the_environment_wins_over_the_stored_value() {
    let _e = env_for(&[(target::ENV_WEBHOOK_ENABLE, "primary", "on"), (target::ENV_WEBHOOK_ENDPOINT, "primary", "http://from-env.test/y"), (target::ENV_WEBHOOK_AUTH_TOKEN, "primary", "env-token")]);
    let test_sub = sub("notify_webhook", "primary", &[("endpoint", "http://stored.test/x"), ("auth_token", "stored-token")]);
    let first = &notify::get_notify_webhook(&test_sub, None).unwrap()["primary"];
    assert_eq!((first.endpoint.host.as_str(), first.auth_token.as_str()), ("from-env.test", "env-token"));
}

#[test]
fn a_target_defined_only_in_the_environment_is_found() {
    let _e = env_for(&[(target::ENV_WEBHOOK_ENABLE, "envonly", "on"), (target::ENV_WEBHOOK_ENDPOINT, "envonly", "http://env-only.test/z")]);
    let got = notify::get_notify_webhook(&HashMap::new(), None).unwrap();
    assert_eq!(got.len(), 1, "targets: {:?}", got.keys().collect::<Vec<_>>());
    assert_eq!(got.values().next().unwrap().endpoint.host, "env-only.test");
}

#[test]
fn bad_webhook_values_fail_the_lookup() {
    let _e = clean();
    let on = |extra: &[(&str, &str)]| {
        let mut settings = vec![("enable", "on"), ("endpoint", "http://hooks.test/x")];
        for (k, value) in extra {
            settings.retain(|(kk, _)| kk != k);
            settings.push((*k, *value));
        }
        notify::get_notify_webhook(&sub("notify_webhook", config::DEFAULT, &settings), None)
    };
    assert!(on(&[]).is_ok());
    assert!(on(&[("endpoint", "")]).is_err(), "an enabled webhook needs an endpoint");
    assert!(on(&[("endpoint", "ftp://hooks.test/x")]).is_err(), "only http(s) endpoints");
    assert!(on(&[("queue_limit", "many")]).is_err());
    assert_eq!(on(&[("queue_dir", "relative/dir")]).err().unwrap().to_string(), "queueDir path should be absolute");
    assert_eq!(on(&[("client_cert", "c.pem")]).err().unwrap().to_string(), "cert and key must be specified as a pair");
    assert!(on(&[("enable", "maybe")]).is_err(), "enable must be a boolean");
}

#[test]
fn unknown_keys_are_rejected_only_for_enabled_targets() {
    let _e = clean();
    let on = sub("notify_webhook", config::DEFAULT, &[("enable", "on"), ("bogus_key", "x")]);
    let error = notify::check_valid_notification_keys_for_sub_sys("notify_webhook", &on).unwrap_err().to_string();
    assert!(error.contains("bogus_key"), "{error}");
    let off = sub("notify_webhook", config::DEFAULT, &[("bogus_key", "x")]);
    notify::check_valid_notification_keys_for_sub_sys("notify_webhook", &off).unwrap();
    notify::check_valid_notification_keys_for_sub_sys("not_a_notify_subsystem", &on).unwrap();
}

#[test]
fn the_legacy_nats_credentials_key_is_tolerated() {
    let _e = clean();
    let test_sub = sub("notify_nats", config::DEFAULT, &[("enable", "on"), (notify::LEGACY_NATS_USER_CREDENTIALS_KEY, "/creds")]);
    notify::check_valid_notification_keys_for_sub_sys("notify_nats", &test_sub).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_enabled_webhook_becomes_a_target_named_by_its_config_name() {
    let _e = clean();
    let config = cfg("notify_webhook", "primary", &[("enable", "on"), ("endpoint", "http://hooks.test/x")]);
    let ts = notify::fetch_sub_sys_targets(&CancellationToken::new(), &config, "notify_webhook", None).await.unwrap();
    assert_eq!(ts.len(), 1);
    assert_eq!(ts[0].id().string(), "primary:webhook");
    assert!(ts[0].store().is_none());
    // Not a notify sub-system, or nothing enabled: no targets, no error.
    assert!(notify::fetch_sub_sys_targets(&CancellationToken::new(), &config, "something_else", None).await.unwrap().is_empty());
    let off = cfg("notify_webhook", "primary", &[("endpoint", "http://hooks.test/x")]);
    assert!(notify::fetch_sub_sys_targets(&CancellationToken::new(), &off, "notify_webhook", None).await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn all_enabled_targets_of_all_sub_systems_land_in_one_list() {
    let _e = clean();
    let mut config = cfg("notify_webhook", "a", &[("enable", "on"), ("endpoint", "http://one.test/x")]);
    config.get_mut("notify_webhook").unwrap().extend(sub("notify_webhook", "b", &[("enable", "on"), ("endpoint", "http://two.test/x")]));
    let enabled_targets: Arc<TargetList> = notify::fetch_enabled_targets(&CancellationToken::new(), &config, None).await.unwrap();
    assert_eq!(ids(&enabled_targets), ["a:webhook", "b:webhook"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_broken_sub_system_fails_the_whole_fetch() {
    let _e = clean();
    let mut config = cfg("notify_webhook", "good", &[("enable", "on"), ("endpoint", "http://one.test/x")]);
    config.insert("notify_nsq".to_string(), sub("notify_nsq", "bad", &[("enable", "on"), ("nsqd_address", "nsqd.test:4150"), ("topic", "t"), ("queue_dir", "relative")]));
    let error = notify::fetch_enabled_targets(&CancellationToken::new(), &config, None).await.err().expect("the nsq target is invalid");
    assert_eq!(error.to_string(), "queueDir path should be absolute", "the error of the sub-system, not a partial list");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn testing_a_sub_system_checks_the_targets_that_must_be_online() {
    let _e = clean();
    let srv = server(200);
    let up = cfg("notify_webhook", "_", &[("enable", "on"), ("endpoint", &srv.url)]);
    let must_be_up: HashMap<String, bool> = [("_".to_string(), true)].into();
    notify::test_sub_sys_notification_targets(&CancellationToken::new(), Some(must_be_up.clone()), &up, "notify_webhook", None).await.unwrap();

    let down = cfg("notify_webhook", "_", &[("enable", "on"), ("endpoint", &format!("http://{}/x", dead_addr()))]);
    let error = notify::test_sub_sys_notification_targets(&CancellationToken::new(), Some(must_be_up), &down, "notify_webhook", None).await.unwrap_err().to_string();
    assert!(error.starts_with("error (_:webhook): "), "{error}");
    // A target that is not required to be online may be down.
    notify::test_sub_sys_notification_targets(&CancellationToken::new(), None, &down, "notify_webhook", None).await.unwrap();
}

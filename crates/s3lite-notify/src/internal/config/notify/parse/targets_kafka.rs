use super::{new_amqp_target, new_elasticsearch_target, new_kafka_target, new_mqtt_target, new_my_sql_target, new_nats_target, new_nsq_target, new_postgre_sql_target, new_redis_target};
use crate::pkg::net as xnet;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::Arc;
use s3lite_ctx::Ctx;
use tokio_util::sync::CancellationToken;
use crate::internal::{config, event, logger};
use crate::internal::config::{KV, KVS};
use crate::internal::event::target;
use crate::internal::config::notify::parse::args_notify::{get_notify_amqp, get_notify_es, get_notify_my_sql, get_notify_nats, get_notify_nsq, get_notify_postgres, get_notify_redis, get_notify_webhook, mqtt_args_from};
use crate::internal::config::notify::parse::constants::{DEFAULT_KAFKA_KVS, DEFAULT_MQTTKVS, DEFAULT_NOTIFICATION_KVS, LEGACY_NATS_USER_CREDENTIALS_KEY, LOG_SUBSYS};
use crate::internal::config::notify::parse::target_env::TargetEnv;
use crate::internal::config::notify::parse::dyn_target::DynTarget;
use crate::internal::config::notify::parse::notify_transport::NotifyTransport;

#[cfg(test)]
#[path = "broker_config_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "enable_validation_tests.rs"]
mod enable_validation_tests;

// TODO(port): pkg crate mapping (env / net) assumed at crate::pkg


// TODO(port): import (used by GetNotifyAMQP below)

// Local shorthand for the reference composite literal `config.KV{Key: k, Value: v}`.
pub(super) fn k_vp(key: &str, value: &str) -> KV {
    KV {
        key: key.to_string(),
        value: value.to_string(),
        ..Default::default()
    }
}

pub(super) fn transport_root_c_as(_transport: &Option<reqwest::Client>) -> Option<Vec<u8>> {
    None
}

pub fn log_once_if(ctx: &Ctx, err: Option<&Error>, id: &str, err_kind: &[&str]) {
    logger::log_once_if(ctx, LOG_SUBSYS, err, id, err_kind);
}

// ErrTargetsOffline - Indicates single/multiple target failures.
pub(crate) fn err_targets_offline() -> Error {
    anyhow!("one or more targets are offline. Check the server info of the admin API for the offline targets")
}

// Merges the config with the environment and builds the args of every enabled target of one kind.
pub(super) fn collect_targets<A>(
    kvs: &HashMap<String, KVS>,
    env_enable: &str,
    defaults: &KVS,
    build: impl Fn(&TargetEnv) -> Result<A>,
) -> Result<HashMap<String, A>> {
    let mut targets: HashMap<String, A> = HashMap::new();
    for (k, kv) in config::merge(kvs, env_enable, defaults) {
        let entry = TargetEnv::new(&k, &kv);
        if !config::parse_bool(&entry.get(env_enable, config::ENABLE))? {
            continue;
        }
        let args = build(&entry)?;
        targets.insert(k, args);
    }
    Ok(targets)
}

// TestSubSysNotificationTargets - tests notification targets of given subsystem
// `ctxTargets` stands for the `config::TargetsFromConfig` context value; None if absent.
pub async fn test_sub_sys_notification_targets(
    ctx: &CancellationToken,
    ctx_targets: Option<HashMap<String, bool>>,
    cfg: &config::Config,
    sub_sys: &str,
    transport: impl Into<NotifyTransport>,
) -> Result<()> {
    check_valid_notification_keys_for_sub_sys(sub_sys, cfg.sub(sub_sys))?;

    let target_list = fetch_sub_sys_targets(ctx, cfg, sub_sys, transport).await?;

    check_targets_state(&target_list, &ctx_targets.unwrap_or_default())
}

// Checks every target (which also initializes it) and closes them all afterwards; a target the map names with `true`
// must be online for the check to pass.
pub fn check_targets_state(target_list: &[Arc<dyn event::Target>], must_be_online: &HashMap<String, bool>) -> Result<()> {
    // for _, target := range targetList { defer target.Close() } -- run after the checks below
    let res = target_list
        .iter()
        .try_for_each(|target| check_target_state(target, must_be_online.get(&target.id().id).copied().unwrap_or(false)));

    for target in target_list.iter() {
        let _ = target.close();
    }

    res
}

// Calls IsActive (which also initializes the target); a target that must be online fails the check when it is not.
fn check_target_state(target: &Arc<dyn event::Target>, must_be_online: bool) -> Result<()> {
    let active = target.is_active();
    if !must_be_online {
        return Ok(());
    }
    let error = match active {
        Ok(true) => return Ok(()),
        Ok(false) => err_targets_offline(),
        Err(error) => error,
    };
    Err(anyhow!("error ({}): {}", target.id(), error))
}

// Instantiates the targets of one kind (the parsed arguments hold the enabled ones only); `make` builds one target from its id
// and args.
fn collect_enabled<A>(parsed: HashMap<String, A>, make: impl Fn(&str, A) -> Result<DynTarget>) -> Result<Vec<DynTarget>> {
    parsed.into_iter().map(|(id, args)| make(&id, args)).collect()
}

pub async fn fetch_sub_sys_targets(
    ctx: &CancellationToken,
    cfg: &config::Config,
    sub_sys: &str,
    transport: impl Into<NotifyTransport>,
) -> Result<Vec<Arc<dyn event::Target>>> {
    check_valid_notification_keys_for_sub_sys(sub_sys, cfg.sub(sub_sys))?;
    let sub = cfg.sub(sub_sys);
    let notify_transport: NotifyTransport = transport.into();
    let transport = notify_transport.client.clone();
    let root_c_as = transport_root_c_as(&transport);

    match sub_sys {
        config::NOTIFY_AMQP_SUB_SYS => collect_enabled(get_notify_amqp(sub)?, new_amqp_target),
        config::NOTIFY_ES_SUB_SYS => collect_enabled(get_notify_es(sub, transport)?, new_elasticsearch_target),
        config::NOTIFY_KAFKA_SUB_SYS => collect_enabled(get_notify_kafka(sub)?, |id, mut args| {
            args.tls.root_c_as = root_c_as.clone();
            new_kafka_target(id, args)
        }),
        config::NOTIFY_MQTT_SUB_SYS => collect_enabled(get_notify_mqtt(sub, root_c_as.clone())?, |id, mut args| {
            args.root_c_as = root_c_as.clone();
            new_mqtt_target(id, args)
        }),
        config::NOTIFY_MY_SQL_SUB_SYS => collect_enabled(get_notify_my_sql(sub)?, new_my_sql_target),
        _ => fetch_store_targets(ctx, sub, sub_sys, notify_transport, root_c_as),
    }
}

// The sub-systems of the second half of `fetchSubSysTargets`; an unknown sub-system has no targets.
fn fetch_store_targets(
    ctx: &CancellationToken,
    sub: &HashMap<String, KVS>,
    sub_sys: &str,
    notify_transport: NotifyTransport,
    root_c_as: Option<Vec<u8>>,
) -> Result<Vec<Arc<dyn event::Target>>> {
    let NotifyTransport { client: transport, tls } = notify_transport;
    match sub_sys {
        config::NOTIFY_NATS_SUB_SYS => collect_enabled(get_notify_nats(sub, root_c_as)?, new_nats_target),
        config::NOTIFY_NSQ_SUB_SYS => collect_enabled(get_notify_nsq(sub)?, new_nsq_target),
        config::NOTIFY_POSTGRES_SUB_SYS => collect_enabled(get_notify_postgres(sub)?, new_postgre_sql_target),
        config::NOTIFY_REDIS_SUB_SYS => collect_enabled(get_notify_redis(sub)?, new_redis_target),
        config::NOTIFY_WEBHOOK_SUB_SYS => collect_enabled(get_notify_webhook(sub, transport.clone())?, |id, mut args| {
            args.tls = tls.clone();
            target::new_webhook_target(ctx.clone(), id, args, Arc::new(log_once_if), transport.clone().map(Arc::new)).map(|target| target as DynTarget)
        }),
        _ => Ok(Vec::new()),
    }
}

// FetchEnabledTargets - Returns a set of configured TargetList
//
// This fails fast: the first sub-system that fails to validate or parse aborts
// the whole call and no target list is returned. A single malformed notify
// sub-system therefore disables bucket notifications for every other target as
// well, since the caller only logs the error and leaves the global target list
// nil. That is the long-standing behavior and is kept deliberately; changing
// it to skip only the broken sub-system would silently degrade a config that
// operators currently expect to fail loudly.
pub async fn fetch_enabled_targets(
    ctx: &CancellationToken,
    cfg: &config::Config,
    transport: impl Into<NotifyTransport>,
) -> Result<Arc<event::TargetList>> {
    let target_list = event::new_target_list(&s3lite_ctx::Ctx::from(ctx));
    let transport: NotifyTransport = transport.into();
    for sub_sys in config::NOTIFY_SUB_SYSTEMS.to_slice() {
        let targets = fetch_sub_sys_targets(ctx, cfg, &sub_sys, transport.clone()).await?;
        // every kind of target names its targets by its own name, so the ids of the sub-systems cannot clash
        target_list.targets.write().extend(targets.into_iter().map(|target| (target.id(), target)));
    }
    Ok(target_list)
}

pub fn check_valid_notification_keys_for_sub_sys(sub_sys: &str, tgt: &HashMap<String, KVS>) -> Result<()> {
    let Some(valid_kvs) = DEFAULT_NOTIFICATION_KVS.get(sub_sys) else { return Ok(()) };
    let mut deprecated_keys: Vec<&str> = Vec::new();
    if sub_sys == config::NOTIFY_NATS_SUB_SYS {
        deprecated_keys = vec![LEGACY_NATS_USER_CREDENTIALS_KEY];
    }
    for (tname, kv) in tgt.iter() {
        let mut sub_sys_target = sub_sys.to_string();
        if tname != config::DEFAULT {
            sub_sys_target = sub_sys.to_string() + config::SUB_SYSTEM_SEPARATOR + tname;
        }
        let (value, ok) = kv.lookup(config::ENABLE);
        if ok && config::parse_bool(&value).unwrap_or(false) {
            config::check_valid_keys(&sub_sys_target, kv, valid_kvs, &deprecated_keys)?;
        }
    }
    Ok(())
}

// GetNotifyKafka - returns a map of registered notification 'kafka' targets
pub(crate) fn get_notify_kafka(kafka_kvs: &HashMap<String, KVS>) -> Result<HashMap<String, target::KafkaArgs>> {
    collect_targets(kafka_kvs, target::ENV_KAFKA_ENABLE, &DEFAULT_KAFKA_KVS, kafka_args_from)
}

fn kafka_args_from(target_env: &TargetEnv) -> Result<target::KafkaArgs> {
    let brokers = kafka_brokers(target_env)?;
    let queue_limit: u64 = target_env.parse(target::ENV_KAFKA_QUEUE_LIMIT, target::KAFKA_QUEUE_LIMIT)?;
    let client_auth: i64 = target_env.parse(target::ENV_KAFKA_TLS_CLIENT_AUTH, target::KAFKA_TLS_CLIENT_AUTH)?;
    let batch_size: u32 = target_env.parse(target::ENV_KAFKA_BATCH_SIZE, target::KAFKA_BATCH_SIZE)?;
    let batch_commit_timeout = s3lite_time::parse_signed_duration(&target_env.get(target::ENV_KAFKA_BATCH_COMMIT_TIMEOUT, target::KAFKA_BATCH_COMMIT_TIMEOUT))?;
    let mut kafka_args = target::KafkaArgs {
        enable: true,
        brokers: brokers,
        topic: target_env.get(target::ENV_KAFKA_TOPIC, target::KAFKA_TOPIC),
        queue_dir: target_env.get(target::ENV_KAFKA_QUEUE_DIR, target::KAFKA_QUEUE_DIR),
        queue_limit: queue_limit,
        version: target_env.get(target::ENV_KAFKA_VERSION, target::KAFKA_VERSION),
        batch_size: batch_size,
        batch_commit_timeout: batch_commit_timeout.to_std(),
        ..Default::default()
    };
    apply_kafka_tls(target_env, &mut kafka_args, client_auth);
    apply_kafka_producer(target_env, &mut kafka_args);
    apply_kafka_sasl(target_env, &mut kafka_args);
    kafka_args.ensure_valid()?;
    Ok(kafka_args)
}

fn kafka_brokers(target_env: &TargetEnv) -> Result<Vec<xnet::Host>> {
    let kafka_brokers = target_env.get(target::ENV_KAFKA_BROKERS, target::KAFKA_BROKERS);
    if kafka_brokers.is_empty() {
        return Err(config::errorf("kafka 'brokers' cannot be empty"));
    }
    kafka_brokers.split(config::VALUE_SEPARATOR).map(|broker| Ok(xnet::parse_host(broker)?)).collect()
}

fn apply_kafka_tls(target_env: &TargetEnv, kafka_args: &mut target::KafkaArgs, client_auth: i64) {
    kafka_args.tls.enable = target_env.is_on(target::ENV_KAFKA_TLS, target::KAFKA_TLS);
    kafka_args.tls.skip_verify = target_env.is_on(target::ENV_KAFKA_TLS_SKIP_VERIFY, target::KAFKA_TLS_SKIP_VERIFY);
    kafka_args.tls.client_auth = client_auth as _; // tls.ClientAuthType(clientAuth)
    kafka_args.tls.client_tls_cert = target_env.get(target::ENV_KAFKA_CLIENT_TLS_CERT, target::KAFKA_CLIENT_TLS_CERT);
    kafka_args.tls.client_tls_key = target_env.get(target::ENV_KAFKA_CLIENT_TLS_KEY, target::KAFKA_CLIENT_TLS_KEY);
}

fn apply_kafka_producer(target_env: &TargetEnv, kafka_args: &mut target::KafkaArgs) {
    kafka_args.producer.compression = target_env.get(target::ENV_KAFKA_PRODUCER_COMPRESSION_CODEC, target::KAFKA_COMPRESSION_CODEC);
    let compression_level: i64 = target_env.get(target::ENV_KAFKA_PRODUCER_COMPRESSION_LEVEL, target::KAFKA_COMPRESSION_LEVEL).parse().unwrap_or(0);
    kafka_args.producer.compression_level = compression_level as _;
}

fn apply_kafka_sasl(target_env: &TargetEnv, kafka_args: &mut target::KafkaArgs) {
    kafka_args.sasl.enable = target_env.is_on(target::ENV_KAFKA_SASL_ENABLE, target::KAFKA_SASL);
    kafka_args.sasl.user = target_env.get(target::ENV_KAFKA_SASL_USERNAME, target::KAFKA_SASL_USERNAME);
    kafka_args.sasl.password = target_env.get(target::ENV_KAFKA_SASL_PASSWORD, target::KAFKA_SASL_PASSWORD);
    kafka_args.sasl.mechanism = target_env.get(target::ENV_KAFKA_SASL_MECHANISM, target::KAFKA_SASL_MECHANISM);
}

// GetNotifyMQTT - returns a map of registered notification 'mqtt' targets
pub(crate) fn get_notify_mqtt(mqtt_kvs: &HashMap<String, KVS>, root_c_as: Option<Vec<u8>>) -> Result<HashMap<String, target::MQTTArgs>> {
    collect_targets(mqtt_kvs, target::ENV_MQTT_ENABLE, &DEFAULT_MQTTKVS, |target_env| mqtt_args_from(target_env, root_c_as.clone()))
}

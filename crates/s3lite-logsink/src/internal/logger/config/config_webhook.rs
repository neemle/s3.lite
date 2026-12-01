use crate::pkg::net as xnet;
use crate::internal::logger::legacy::{LEGACY_ENV_AUDIT_LOGGER_HTTP_ENDPOINT, LEGACY_ENV_LOGGER_HTTP_ENDPOINT};
use s3lite_ctx::Ctx;
use s3lite_logger::internal::logger::log_once_if;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use crate::internal::config;
use crate::internal::config::{KV, KVS};
use crate::internal::logger::target::{http, kafka};
use crate::pkg::env;
use std::time::Duration;
use s3lite_time::{SignedDuration, parse_signed_duration};
use crate::internal::logger::config::Console;
use crate::internal::logger::config::constants::{AUDIT_WEBHOOK, AUTH_TOKEN, BATCH_SIZE, CLIENT_CERT, CLIENT_KEY, DEFAULT_AUDIT_KAFKA_KVS, DEFAULT_AUDIT_WEBHOOK_KVS, DEFAULT_LOGGER_WEBHOOK_KVS, ENDPOINT, ENV_KAFKA_BROKERS, ENV_KAFKA_CLIENT_TLS_CERT, ENV_KAFKA_CLIENT_TLS_KEY, ENV_KAFKA_ENABLE, ENV_KAFKA_QUEUE_DIR, ENV_KAFKA_QUEUE_SIZE, ENV_KAFKA_SASL_ENABLE, ENV_KAFKA_SASL_MECHANISM, ENV_KAFKA_SASL_PASSWORD, ENV_KAFKA_SASL_USERNAME, ENV_KAFKA_TLS, ENV_KAFKA_TLS_CLIENT_AUTH, ENV_KAFKA_TLS_SKIP_VERIFY, ENV_KAFKA_TOPIC, ENV_KAFKA_VERSION, HTTP_TIMEOUT, KAFKA_BROKERS, KAFKA_CLIENT_TLS_CERT, KAFKA_CLIENT_TLS_KEY, KAFKA_QUEUE_DIR, KAFKA_QUEUE_SIZE, KAFKA_SASL, KAFKA_SASL_MECHANISM, KAFKA_SASL_PASSWORD, KAFKA_SASL_USERNAME, KAFKA_TLS, KAFKA_TLS_CLIENT_AUTH, KAFKA_TLS_SKIP_VERIFY, KAFKA_TOPIC, KAFKA_VERSION, LOGGER_WEBHOOK, MAX_RETRY, PROXY, QUEUE_DIR, QUEUE_SIZE, RETRY_INTERVAL};
use crate::internal::logger::config::config_sub::parse_http_timeout;
use crate::internal::logger::config::Config;
use crate::internal::logger::config::webhook_env::WebhookEnv;
use crate::internal::logger::config::webhook_spec::WebhookSpec;
use super::constants::{DEFAULT_WEBHOOK_HTTP_TIMEOUT, DEFAULT_WEBHOOK_QUEUE_SIZE};

pub(crate) fn err_invalid_queue_size() -> Error {
    anyhow!("invalid queue_size value")
}

pub(crate) fn err_invalid_batch_size() -> Error {
    anyhow!("invalid batch_size value")
}

// config.KV{Key, Value} literal shorthand.
pub(super) fn kv(key: &str, value: &str) -> KV {
    KV {
        key: key.to_string(),
        value: value.to_string(),
        ..Default::default()
    }
}

// NewConfig - initialize new logger config.
pub fn new_config() -> Config {
    

    Config {
        // Console logging is on by default
        console: Console { enabled: true },
        http: HashMap::new(),
        audit_webhook: HashMap::new(),
        audit_kafka: HashMap::new(),
    }
}

pub(crate) fn get_cfg_val(env_name: &str, key: &str, default_value: &str) -> String {
    let mut env_name = env_name.to_string();
    if key != config::DEFAULT {
        env_name = env_name + config::DEFAULT + key;
    }
    env::get_value(&env_name, default_value)
}

// The logger webhook targets that the legacy environment variables name.
pub(crate) fn legacy_logger_webhook_config(ctx: &Ctx) -> Config {
    let mut cfg = new_config();
    // Load HTTP logger from the environment if found
    load_legacy_http_targets(ctx, LEGACY_ENV_LOGGER_HTTP_ENDPOINT, "logger-webhook-", &mut cfg.http);
    cfg
}

// The audit webhook targets that the legacy environment variables name.
pub(crate) fn legacy_audit_webhook_config(ctx: &Ctx) -> Config {
    let mut cfg = new_config();
    load_legacy_http_targets(ctx, LEGACY_ENV_AUDIT_LOGGER_HTTP_ENDPOINT, "audit-webhook-", &mut cfg.audit_webhook);
    cfg
}

// legacyTargetNames lists the targets named by the legacy endpoint ENVs of `envName`.
fn legacy_target_names(env_name: &str) -> Vec<String> {
    let prefix = format!("{}{}", env_name, config::DEFAULT);
    let mut targets: Vec<String> = Vec::new();
    for k in env::list_all(env_name).iter() {
        let target = k.strip_prefix(&prefix).unwrap_or(k);
        targets.push(if target == env_name { config::DEFAULT.to_string() } else { target.to_string() });
    }
    targets
}

// loadLegacyHTTPTargets adds the enabled legacy ENV targets of `envName` to `targets`; an endpoint that does not
// parse is logged (once, under `logIDPrefix`) and skipped.
fn load_legacy_http_targets(ctx: &Ctx, env_name: &str, log_id_prefix: &str, targets: &mut HashMap<String, http::Config>) {
    for target in legacy_target_names(env_name) {
        let endpoint = get_cfg_val(env_name, &target, "");
        if endpoint == "" {
            continue;
        }
        match xnet::parse_httpurl(&endpoint) {
            Ok(url) => {
                targets.insert(target, http::Config {
                    enabled: true,
                    endpoint: Some(url),
                    queue_size: DEFAULT_WEBHOOK_QUEUE_SIZE,
                    http_timeout: DEFAULT_WEBHOOK_HTTP_TIMEOUT,
                    ..Default::default()
                });
            }
            Err(error) => log_once_if(ctx, "logging", Some(&error), &(log_id_prefix.to_string() + &endpoint), &[]),
        }
    }
}

pub(crate) fn lookup_audit_kafka_config(scfg: &config::Config, mut cfg: Config) -> Result<Config> {
    let sub = scfg.get(config::AUDIT_KAFKA_SUB_SYS).cloned().unwrap_or_default();
    for (k, kv) in config::merge(&sub, ENV_KAFKA_ENABLE, &DEFAULT_AUDIT_KAFKA_KVS) {
        let enabled_cfg_val = get_cfg_val(ENV_KAFKA_ENABLE, &k, &kv.get_value(config::ENABLE));
        let enabled = config::parse_bool(&enabled_cfg_val)?;
        if !enabled {
            continue;
        }
        let kafka_args = kafka_target_config(&k, &kv)?;
        cfg.audit_kafka.insert(k, kafka_args);
    }

    Ok(cfg)
}

// kafkaTargetConfig reads the settings of the enabled kafka target `k` (the ENVs override the stored values).
fn kafka_target_config(key: &str, kv: &KVS) -> Result<kafka::Config> {
    let kafka_brokers = get_cfg_val(ENV_KAFKA_BROKERS, key, &kv.get_value(KAFKA_BROKERS));
    if kafka_brokers.is_empty() {
        return Err(config::errorf("kafka 'brokers' cannot be empty".to_string()).into());
    }
    let mut brokers: Vec<xnet::Host> = Vec::new();
    for broker in kafka_brokers.split(config::VALUE_SEPARATOR) {
        brokers.push(xnet::parse_host(broker)?);
    }

    let client_auth_cfg_val = get_cfg_val(ENV_KAFKA_TLS_CLIENT_AUTH, key, &kv.get_value(KAFKA_TLS_CLIENT_AUTH));
    let client_auth: isize = client_auth_cfg_val.parse()?;

    let mut kafka_args = kafka::Config {
        enabled: true,
        brokers: brokers,
        topic: get_cfg_val(ENV_KAFKA_TOPIC, key, &kv.get_value(KAFKA_TOPIC)),
        version: get_cfg_val(ENV_KAFKA_VERSION, key, &kv.get_value(KAFKA_VERSION)),
        ..Default::default()
    };
    apply_kafka_tls(&mut kafka_args, key, kv, client_auth);
    apply_kafka_sasl(&mut kafka_args, key, kv);

    kafka_args.queue_dir = get_cfg_val(ENV_KAFKA_QUEUE_DIR, key, &kv.get_value(KAFKA_QUEUE_DIR));

    let queue_size_cfg_val = get_cfg_val(ENV_KAFKA_QUEUE_SIZE, key, &kv.get_value(KAFKA_QUEUE_SIZE));
    let queue_size: isize = queue_size_cfg_val.parse()?;
    if queue_size <= 0 {
        return Err(err_invalid_queue_size());
    }
    kafka_args.queue_size = queue_size as _;
    Ok(kafka_args)
}

fn apply_kafka_tls(kafka_args: &mut kafka::Config, key: &str, kv: &KVS, client_auth: isize) {
    kafka_args.tls.enable = get_cfg_val(ENV_KAFKA_TLS, key, &kv.get_value(KAFKA_TLS)) == config::ENABLE_ON;
    kafka_args.tls.skip_verify = get_cfg_val(ENV_KAFKA_TLS_SKIP_VERIFY, key, &kv.get_value(KAFKA_TLS_SKIP_VERIFY)) == config::ENABLE_ON;
    kafka_args.tls.client_auth = client_auth as _; // tls.ClientAuthType(clientAuth)
    kafka_args.tls.client_tls_cert = get_cfg_val(ENV_KAFKA_CLIENT_TLS_CERT, key, &kv.get_value(KAFKA_CLIENT_TLS_CERT));
    kafka_args.tls.client_tls_key = get_cfg_val(ENV_KAFKA_CLIENT_TLS_KEY, key, &kv.get_value(KAFKA_CLIENT_TLS_KEY));
}

fn apply_kafka_sasl(kafka_args: &mut kafka::Config, key: &str, kv: &KVS) {
    kafka_args.sasl.enable = get_cfg_val(ENV_KAFKA_SASL_ENABLE, key, &kv.get_value(KAFKA_SASL)) == config::ENABLE_ON;
    kafka_args.sasl.user = get_cfg_val(ENV_KAFKA_SASL_USERNAME, key, &kv.get_value(KAFKA_SASL_USERNAME));
    kafka_args.sasl.password = get_cfg_val(ENV_KAFKA_SASL_PASSWORD, key, &kv.get_value(KAFKA_SASL_PASSWORD));
    kafka_args.sasl.mechanism = get_cfg_val(ENV_KAFKA_SASL_MECHANISM, key, &kv.get_value(KAFKA_SASL_MECHANISM));
}

pub(crate) fn lookup_logger_webhook_config(scfg: &config::Config, mut cfg: Config) -> Result<Config> {
    lookup_webhook_targets(scfg, &LOGGER_WEBHOOK, &DEFAULT_LOGGER_WEBHOOK_KVS, &mut cfg.http)?;
    Ok(cfg)
}

pub(crate) fn lookup_audit_webhook_config(scfg: &config::Config, mut cfg: Config) -> Result<Config> {
    lookup_webhook_targets(scfg, &AUDIT_WEBHOOK, &DEFAULT_AUDIT_WEBHOOK_KVS, &mut cfg.audit_webhook)?;
    Ok(cfg)
}

// lookupWebhookTargets adds the enabled targets of a webhook sub-system to `targets`.
fn lookup_webhook_targets(
    scfg: &config::Config,
    spec: &WebhookSpec,
    defaults: &KVS,
    targets: &mut HashMap<String, http::Config>,
) -> Result<()> {
    let sub = scfg.get(spec.sub_sys).cloned().unwrap_or_default();
    for (k, kv) in config::merge(&sub, spec.env.enable, defaults) {
        if targets.get(&k).is_some_and(|config| config.enabled) {
            // This target is already enabled using the
            // legacy environment variables, ignore.
            continue;
        }
        let mut sub_sys_target = spec.sub_sys.to_string();
        if k != config::DEFAULT {
            sub_sys_target = sub_sys_target + config::SUB_SYSTEM_SEPARATOR + &k;
        }
        config::check_valid_keys(&sub_sys_target, &kv, defaults, &[])?;
        let enable_cfg_val = get_cfg_val(spec.env.enable, &k, &kv.get_value(config::ENABLE));
        if !config::parse_bool(&enable_cfg_val).is_ok_and(|enable| enable) {
            continue;
        }
        let target = webhook_target(&spec.env, &k, &kv)?;
        targets.insert(k.clone(), http::Config { name: spec.name_prefix.to_string() + &k, ..target });
    }
    Ok(())
}

// webhookTarget reads and validates the settings of the enabled webhook target `k` (the ENVs override the stored
// values).
fn webhook_target(env: &WebhookEnv, k: &str, kv: &KVS) -> Result<http::Config> {
    let get = |env_name: &str, key: &str| get_cfg_val(env_name, k, &kv.get_value(key));
    let url = xnet::parse_httpurl(&get(env.endpoint, ENDPOINT))?;
    let client_cert = get(env.client_cert, CLIENT_CERT);
    let client_key = get(env.client_key, CLIENT_KEY);
    config::ensure_cert_and_key(&client_cert, &client_key)?;
    let queue_size = parse_queue_size(&get(env.queue_size, QUEUE_SIZE))?;
    let batch_size = parse_batch_size(&get(env.batch_size, BATCH_SIZE))?;
    let max_retry = parse_max_retry(&get(env.max_retry, MAX_RETRY))?;
    let retry_interval = parse_retry_interval(&get(env.retry_interval, RETRY_INTERVAL))?;
    let http_timeout_val = parse_http_timeout(&get(env.http_timeout, HTTP_TIMEOUT))?;

    Ok(http::Config {
        http_timeout: http_timeout_val,
        enabled: true,
        endpoint: Some(url),
        auth_token: get(env.auth_token, AUTH_TOKEN),
        client_cert: client_cert,
        client_key: client_key,
        proxy: env.proxy.map(|proxy_env| get(proxy_env, PROXY)).unwrap_or_default(),
        batch_size: batch_size as _,
        queue_size: queue_size as _,
        queue_dir: get(env.queue_dir, QUEUE_DIR),
        max_retry: max_retry as _,
        retry_intvl: retry_interval,
        ..Default::default()
    })
}

fn parse_queue_size(value: &str) -> Result<isize> {
    let queue_size: isize = value.parse()?;
    if queue_size <= 0 {
        return Err(err_invalid_queue_size());
    }
    Ok(queue_size)
}

fn parse_batch_size(value: &str) -> Result<isize> {
    let batch_size: isize = value.parse()?;
    if batch_size <= 0 {
        return Err(err_invalid_batch_size());
    }
    Ok(batch_size)
}

fn parse_max_retry(value: &str) -> Result<isize> {
    let max_retry: isize = value.parse()?;
    if max_retry < 0 {
        return Err(anyhow!("invalid {value} max_retry"));
    }
    Ok(max_retry)
}

fn parse_retry_interval(value: &str) -> Result<Duration> {
    let retry_interval = parse_signed_duration(value)?;
    if retry_interval > SignedDuration(60_000_000_000) {
        return Err(anyhow!("maximum allowed value for retry interval is '1m': {value}"));
    }
    Ok(retry_interval.to_std())
}

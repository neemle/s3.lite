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
use crate::internal::config::notify::parse::args_notify::amqp091_parse_uri;
use crate::internal::config::notify::parse::target_env::TargetEnv;

pub(super) fn amqp_args_from(target_env: &TargetEnv) -> Result<target::AMQPArgs> {
    let url = amqp091_parse_uri(&target_env.get(target::ENV_AMQPURL, target::AMQP_URL))?;
    let delivery_mode: i64 = target_env.parse(target::ENV_AMQP_DELIVERY_MODE, target::AMQP_DELIVERY_MODE)?;
    let queue_limit: u64 = target_env.parse(target::ENV_AMQP_QUEUE_LIMIT, target::AMQP_QUEUE_LIMIT)?;
    let amqp_args = target::AMQPArgs {
        enable: true,
        url: url,
        exchange: target_env.get(target::ENV_AMQP_EXCHANGE, target::AMQP_EXCHANGE),
        routing_key: target_env.get(target::ENV_AMQP_ROUTING_KEY, target::AMQP_ROUTING_KEY),
        exchange_type: target_env.get(target::ENV_AMQP_EXCHANGE_TYPE, target::AMQP_EXCHANGE_TYPE),
        delivery_mode: delivery_mode as u8,
        mandatory: target_env.is_on(target::ENV_AMQP_MANDATORY, target::AMQP_MANDATORY),
        immediate: target_env.is_on(target::ENV_AMQP_IMMEDIATE, target::AMQP_IMMEDIATE),
        durable: target_env.is_on(target::ENV_AMQP_DURABLE, target::AMQP_DURABLE),
        internal: target_env.is_on(target::ENV_AMQP_INTERNAL, target::AMQP_INTERNAL),
        no_wait: target_env.is_on(target::ENV_AMQP_NO_WAIT, target::AMQP_NO_WAIT),
        auto_deleted: target_env.is_on(target::ENV_AMQP_AUTO_DELETED, target::AMQP_AUTO_DELETED),
        publisher_confirms: target_env.is_on(target::ENV_AMQP_PUBLISHER_CONFIRMS, target::AMQP_PUBLISHER_CONFIRMS),
        queue_dir: target_env.get(target::ENV_AMQP_QUEUE_DIR, target::AMQP_QUEUE_DIR),
        queue_limit: queue_limit,
        ..Default::default()
    };
    amqp_args.ensure_valid()?;
    Ok(amqp_args)
}

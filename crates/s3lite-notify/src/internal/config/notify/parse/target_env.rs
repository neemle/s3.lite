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

// Resolves the settings of one merged target entry: each one comes from the environment variable
// `<ENV>[_<id>]` when set, from the config value otherwise.
pub(super) struct TargetEnv<'a> {
    pub(super) id: &'a str,
    pub(super) kv: &'a KVS,
}

impl<'a> TargetEnv<'a> {
pub(super) fn new(id: &'a str, kv: &'a KVS) -> Self {
        Self { id, kv }
    }

// The environment variable name of a setting, suffixed with the target id unless it is the default one.
    fn env_name(&self, env_base: &str) -> String {
        if self.id == config::DEFAULT {
            env_base.to_string()
        } else {
            env_base.to_string() + config::DEFAULT + self.id
        }
    }

pub(super) fn get(&self, env_base: &str, key: &str) -> String {
        self.or_env(env_base, &self.kv.get_value(key))
    }

// The raw config value of a key (no environment override).
    pub(super) fn raw(&self, key: &str) -> String {
        self.kv.get_value(key)
    }

// `value` unless the environment variable of the setting is set.
    pub(super) fn or_env(&self, env_base: &str, value: &str) -> String {
        env::get_value(&self.env_name(env_base), value)
    }

pub(super) fn is_on(&self, env_base: &str, key: &str) -> bool {
        self.get(env_base, key) == config::ENABLE_ON
    }

pub(super) fn parse<T>(&self, env_base: &str, key: &str) -> Result<T>
    where
        T: std::str::FromStr,
        T::Err: std::error::Error + Send + Sync + 'static,
    {
        Ok(self.get(env_base, key).parse::<T>()?)
    }
}

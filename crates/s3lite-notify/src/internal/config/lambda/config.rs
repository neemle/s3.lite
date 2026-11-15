//! PORT OF go-src/internal/config/lambda/config.go (40 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::event::target;

// Config - lambda target configuration structure, holds
// information about various lambda targets.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(rename = "webhook")]
    pub Webhook: HashMap<String, target::WebhookArgs>,
}

pub const defaultTarget: &str = "1";

// NewConfig - initialize lambda config.
pub fn NewConfig() -> Config {
    // Make sure to initialize lambda targets
    let mut cfg = Config {
        Webhook: HashMap::new(),
    };
    cfg.Webhook.insert(defaultTarget.to_string(), target::WebhookArgs::default());
    cfg
}

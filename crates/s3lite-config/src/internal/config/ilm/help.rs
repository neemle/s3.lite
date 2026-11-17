//! PORT OF go-src/internal/config/ilm/help.go (52 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::sync::LazyLock;

use crate::internal::config;
use crate::internal::config::{HelpKV, HelpKVS};

pub const transitionWorkers: &str = "transition_workers";
pub const expirationWorkers: &str = "expiration_workers";
// EnvILMTransitionWorkers env variable to configure number of transition workers
pub const EnvILMTransitionWorkers: &str = "S3LITE_ILM_TRANSITION_WORKERS";
// EnvILMExpirationWorkers env variable to configure number of expiration workers
pub const EnvILMExpirationWorkers: &str = "S3LITE_ILM_EXPIRATION_WORKERS";

pub fn defaultHelpPostfix(key: &str) -> String {
    config::DefaultHelpPostfix(&DefaultKVS, key)
}

// Help holds configuration keys and their default values for the ILM
// subsystem
pub static Help: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HelpKV {
            Key: transitionWorkers.to_string(),
            Type: "number".to_string(),
            Description: format!("{}{}", "set the number of transition workers", defaultHelpPostfix(transitionWorkers)),
            Optional: true,
            ..Default::default()
        },
        HelpKV {
            Key: expirationWorkers.to_string(),
            Type: "number".to_string(),
            Description: format!("{}{}", "set the number of expiration workers", defaultHelpPostfix(expirationWorkers)),
            Optional: true,
            ..Default::default()
        },
    ])
});

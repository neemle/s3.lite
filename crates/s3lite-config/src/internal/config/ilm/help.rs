//! PORT OF go-src/internal/config/ilm/help.go (52 lines)
#![warn(unused_must_use)]
use crate::internal::config::ilm::ilm::DEFAULT_KVS;
use base64::Engine as _;

use std::sync::LazyLock;

use crate::internal::config;
use crate::internal::config::{HelpKV, HelpKVS};

pub(crate) const TRANSITION_WORKERS: &str = "transition_workers";
pub(crate) const EXPIRATION_WORKERS: &str = "expiration_workers";
// EnvILMTransitionWorkers env variable to configure number of transition workers
pub(crate) const ENV_ILM_TRANSITION_WORKERS: &str = "S3LITE_ILM_TRANSITION_WORKERS";
// EnvILMExpirationWorkers env variable to configure number of expiration workers
pub(crate) const ENV_ILM_EXPIRATION_WORKERS: &str = "S3LITE_ILM_EXPIRATION_WORKERS";

pub fn default_help_postfix(key: &str) -> String {
    config::default_help_postfix(&DEFAULT_KVS, key)
}

// Help holds configuration keys and their default values for the ILM
// subsystem
pub static HELP: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HelpKV {
            key: TRANSITION_WORKERS.to_string(),
            type_: "number".to_string(),
            description: format!("{}{}", "set the number of transition workers", default_help_postfix(TRANSITION_WORKERS)),
            optional: true,
            ..Default::default()
        },
        HelpKV {
            key: EXPIRATION_WORKERS.to_string(),
            type_: "number".to_string(),
            description: format!("{}{}", "set the number of expiration workers", default_help_postfix(EXPIRATION_WORKERS)),
            optional: true,
            ..Default::default()
        },
    ])
});

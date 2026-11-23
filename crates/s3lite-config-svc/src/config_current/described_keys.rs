use crate::cmd::{GLOBAL_CONTEXT, ObjectLayer};
use s3lite_admin_types as admin_types;
use crate::internal::config;
use crate::cmd::{
    AppState,
    read_server_config_with,
};
use anyhow::Result;

/// The help of the keys of a sub-system. Only for multiple targets, make sure to list the ENV, for regular k/v EnableKey is
/// implicit, for ENVs we cannot make it implicit.
pub(super) fn described_keys(sub_sys: &str, keys_help: &config::HelpKVS, multiple_targets: bool, env_only: bool) -> config::HelpKVS {
    let mut described = config::HelpKVS(vec![]);
    if multiple_targets {
        described.0.push(config::HelpKV {
            key: help_key(sub_sys, admin_types::ENABLE_KEY, env_only),
            description: format!("enable {sub_sys} target, default is 'off'"),
            optional: false,
            type_: "on|off".to_string(),
            ..Default::default()
        });
    }
    for key_help in &keys_help.0 {
        described.0.push(config::HelpKV {
            key: help_key(sub_sys, &key_help.key, env_only),
            description: key_help.description.clone(),
            optional: key_help.optional,
            type_: key_help.type_.clone(),
            ..Default::default()
        });
    }
    described
}

/// The key of a help entry: the environment variable that sets it, or the key itself.
fn help_key(sub_sys: &str, key: &str, env_only: bool) -> String {
    if env_only {
        return format!("{}{}{}{}", config::ENV_PREFIX, sub_sys.to_uppercase(), config::ENV_WORD_DELIMITER, key.to_uppercase());
    }
    key.to_string()
}

pub async fn get_valid_config_with(app: &AppState, obj_api: &dyn ObjectLayer) -> Result<config::Config> {
    read_server_config_with(app, &GLOBAL_CONTEXT, obj_api, &[]).await
}

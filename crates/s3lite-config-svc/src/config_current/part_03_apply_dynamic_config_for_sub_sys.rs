use crate::config_current::top_level_help;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_xl_storage::cmd::rename;
use base64::Engine as _;
use crate::ReaderPtr as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use crate::cmd::AppState;
use serde::Deserialize;
use anyhow::Result;
use serde::Serialize;
use crate::cmd::read_server_config_with;
use s3lite_admin_types as admin_types;
use crate::internal::config;



fn help_lookup(help: &config::HelpKVS, key: &str) -> Option<config::HelpKV> {
    let (found, ok) = help.lookup(key);
    if ok { Some(found) } else { None }
}

/// Help - return sub-system level help
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Help {
    #[serde(rename = "subSys")]
    pub sub_sys: String,
    #[serde(rename = "description")]
    pub description: String,
    #[serde(rename = "multipleTargets")]
    pub multiple_targets: bool,
    #[serde(rename = "keysHelp")]
    pub keys_help: config::HelpKVS,
}

/// GetHelp - returns help for sub-sys, a key for a sub-system or all the help.
pub fn get_help(sub_sys: &str, key: &str, env_only: bool) -> Result<Help> {
    if sub_sys.is_empty() {
        return Ok(Help { keys_help: config::HELP_SUB_SYS_MAP.read().get(sub_sys).cloned().unwrap_or_default(), ..Default::default() });
    }
    let sub_sys = sub_sys.split_once(config::SUB_SYSTEM_SEPARATOR).map_or(sub_sys, |(head, _)| head);

    let unknown_sub_system = || config::errorf(&format!("unknown sub-system {sub_sys}"));
    let top_level_help = help_lookup(&config::HELP_SUB_SYS_MAP.read().get("").cloned().unwrap_or_default(), sub_sys).or_else(|| config::HELP_DEPRECATED_SUB_SYS_MAP.read().get(sub_sys).cloned());
    let sub_sys_help = top_level_help.ok_or_else(unknown_sub_system)?;

    let mut keys_help = config::HELP_SUB_SYS_MAP.read().get(sub_sys).cloned().ok_or_else(unknown_sub_system)?;
    if !key.is_empty() {
        let Some(value) = help_lookup(&keys_help, key) else {
            return Err(config::errorf(&format!("unknown key {key} for sub-system {sub_sys}")));
        };
        keys_help = config::HelpKVS(vec![value]);
    }

    Ok(Help {
        sub_sys: sub_sys.to_string(),
        description: sub_sys_help.description.clone(),
        multiple_targets: sub_sys_help.multiple_targets,
        keys_help: described_keys(sub_sys, &keys_help, sub_sys_help.multiple_targets, env_only),
    })
}

/// The help of the keys of a sub-system. Only for multiple targets, make sure to list the ENV, for regular k/v EnableKey is
/// implicit, for ENVs we cannot make it implicit.
fn described_keys(sub_sys: &str, keys_help: &config::HelpKVS, multiple_targets: bool, env_only: bool) -> config::HelpKVS {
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

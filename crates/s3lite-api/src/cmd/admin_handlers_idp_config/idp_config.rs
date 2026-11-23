use crate::cmd::*;
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult};
use crate::internal::config;
use crate::admin_types;
use crate::pkg::{ldap, policy};
use crate::s3_client::pkg::set;
use crate::cmd::admin_handlers_idp_config::failable::Failable;
use crate::cmd::admin_handlers_idp_config::idp_kind::IdpKind;

/// The identity provider of the route, when its type is one of those.
pub fn idp_config_type(call: &AdminCall) -> Failable<IdpKind> {
    IdpKind::of(&call.var("type")).ok_or_else(|| call.fail(ERR_ADMIN_CONFIG_INVALID_IDP_TYPE))
}

/// The name of the config to add or update (`_` is the default one). LDAP has no named configs.
pub(super) fn idp_target(call: &AdminCall, kind: IdpKind) -> Failable<String> {
    let cfg_name = call.var("name");
    if kind == IdpKind::Ldap && cfg_name != admin_types::DEFAULT {
        // LDAP does not support multiple configurations. So cfgName must be empty or `admin_types.Default`.
        return Err(call.fail(ERR_ADMIN_CONFIG_LDAP_NON_DEFAULT_CONFIG_NAME));
    }
    Ok(cfg_name)
}

/// The config input as the key-value line of the sub-system and target (`identity_openid:dex1 key=value ...`).
pub fn idp_config_line(sub_sys: &str, cfg_target: &str, kv: &[u8]) -> String {
    let tgt_suffix = if cfg_target == admin_types::DEFAULT { String::new() } else { format!("{}{}", config::SUB_SYSTEM_SEPARATOR, cfg_target) };
    format!("{}{}{}{}", sub_sys, tgt_suffix, config::KV_SPACE_SEPARATOR, String::from_utf8_lossy(kv))
}

pub fn handle_create_update_validation(iam: &IamState, server_config: &config::Config, kind: IdpKind, cfg_target: &str, is_update: bool) -> APIErrorCode {
    if cfg_target != admin_types::DEFAULT {
        // This cannot give an error at this point.
        let sub_sys_targets = server_config.get_available_targets(kind.sub_sys()).unwrap_or_default();
        let sub_sys_targets_set = set::create_string_set(sub_sys_targets);
        if is_update && !sub_sys_targets_set.includes(cfg_target) {
            return ERR_ADMIN_CONFIG_IDP_CFG_NAME_DOES_NOT_EXIST;
        }
        if !is_update && sub_sys_targets_set.includes(cfg_target) {
            return ERR_ADMIN_CONFIG_IDP_CFG_NAME_ALREADY_EXISTS;
        }

        return ERR_NONE;
    }

    // For the default configuration name, since it will always be an available
    // target, we need to check if a configuration value has been set previously
    // to figure out if this is a valid create or update API call.

    // This cannot really error (FIXME: improve the type for GetConfigInfo)
    let cfg_infos: Vec<admin_types::IDPCfgInfo> = match kind {
        IdpKind::OpenId => iam.iam_sys.open_id_config().read().get_config_info(server_config, cfg_target).unwrap_or_default(),
        IdpKind::Ldap => iam.iam_sys.ldap_config().read().get_config_info(server_config, cfg_target).unwrap_or_default(),
    };

    if !cfg_infos.is_empty() && !is_update {
        return ERR_ADMIN_CONFIG_IDP_CFG_NAME_ALREADY_EXISTS;
    }
    if cfg_infos.is_empty() && is_update {
        return ERR_ADMIN_CONFIG_IDP_CFG_NAME_DOES_NOT_EXIST;
    }
    ERR_NONE
}

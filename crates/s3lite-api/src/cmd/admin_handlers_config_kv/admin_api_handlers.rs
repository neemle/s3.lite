use crate::cmd::*;
use crate::prelude::*;
use crate::internal::config::identity::ldap as xldap;
use crate::internal::config::identity::plugin as idplugin;
use crate::internal::config::policy::plugin as polplugin;
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult};
use s3lite_ctx::Ctx;
use crate::internal::config;
use crate::pkg::policy;
use crate::admin_types;
use crate::internal::config::{etcd, storageclass};
use crate::internal::config::identity::openid;
use crate::cmd::admin_handlers_config_kv::admin_handlers_config_kv_functions::{apply_dynamic, config_body, parse_history_count, restart_reply, set_config_kv, split_sub_sys_key};
use crate::cmd::admin_handlers_config_kv::bad_config_err::BadConfigErr;

impl AdminAPIHandlers {
// DelConfigKVHandler - DELETE /api/v1/config/kv
    pub(crate) async fn del_config_kv_handler(&self, mut call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::CONFIG_UPDATE_ADMIN_ACTION).await?;
        let kv_bytes = config_body(&mut call).await?;
        let (sub_sys, _, _, sub_sys_err) = config::get_sub_sys(&String::from_utf8_lossy(&kv_bytes));
        if let Some(error) = sub_sys_err {
            return Err(call.fail_err(&error));
        }
        let mut cfg = read_server_config_with(self.app, &call.ctx, &*object_api, &[]).await.map_err(|error| call.fail_err(&error))?;
        cfg.del_from(&mut std::io::Cursor::new(&kv_bytes)).map_err(|error| call.fail_err(&error))?;
        // A key that is reset has its default again: what was valid stays valid, so there is nothing to validate.
        save_server_config_with(self.app.host_ports(), &call.ctx, &*object_api, &cfg).await.map_err(|error| call.fail_err(&error))?;
        // freshly retrieve the config so that default values are loaded for reset config
        let cfg = get_valid_config_with(self.app, &*object_api).await.map_err(|error| call.fail_err(&error))?;
        let dynamic = config::SUB_SYSTEMS_DYNAMIC.includes(&sub_sys);
        if dynamic {
            apply_dynamic(self.app, &call.ctx, &*object_api, &cfg, &sub_sys).await;
        }
        restart_reply(&call, !dynamic)
    }
}

impl AdminAPIHandlers {
// SetConfigKVHandler - PUT /api/v1/config/kv
    pub(crate) async fn set_config_kv_handler(&self, mut call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::CONFIG_UPDATE_ADMIN_ACTION).await?;
        let kv_bytes = config_body(&mut call).await?;
        let result = match set_config_kv(self.app, &call.ctx, &*object_api, &kv_bytes).await {
            Ok(result) => result,
            Err(error) if s3lite_errkit::find::<_, BadConfigErr>(&error).is_some() => return Err(call.fail_text(ERR_ADMIN_CONFIG_BAD_JSON, &error.to_string())),
            Err(error) => return Err(call.fail_err(&error)),
        };
        if result.dynamic {
            apply_dynamic(self.app, &call.ctx, &*object_api, &result.cfg, &result.sub_sys).await;
        }
        restart_reply(&call, !result.dynamic)
    }
}

impl AdminAPIHandlers {
// GetConfigKVHandler - GET /api/v1/config/kv?key={key}
    //
    // `key` can be one of three forms:
    // 1. `subsys:target` -> request for config of a single subsystem and target pair.
    // 2. `subsys:` -> request for config of a single subsystem and the default target.
    // 3. `subsys` -> request for config of all targets for the given subsystem.
    //
    // This is a reporting API and config secrets are redacted in the response.
    pub(crate) async fn get_config_kv_handler(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::CONFIG_UPDATE_ADMIN_ACTION).await?;
        let config = (*self.host.server_config.snapshot()).clone().unwrap_or_default();
        let (sub_sys, target) = split_sub_sys_key(&call.form("key"));
        let sub_sys_configs = config.get_subsys_info(&sub_sys, &target, true).map_err(|error| call.fail_err(&error))?;
        let mut text = String::new();
        for sub_sys_config in sub_sys_configs.iter() {
            sub_sys_config.write_to(&mut text, false);
        }
        call.ok_text(text)
    }

// ClearConfigHistoryKVHandler - DELETE /api/v1/config/history/{restoreId} (`all` clears the whole history)
    pub(crate) async fn clear_config_history_kv_handler(&self, call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::CONFIG_UPDATE_ADMIN_ACTION).await?;
        let restore_id = call.var("restoreId");
        if restore_id != "all" {
            del_server_config_history(&call.ctx, &*object_api, &restore_id).await.map_err(|error| call.fail_err(&error))?;
            return call.ok();
        }
        let ch_entries = list_server_config_history(&AuthCtx::of(self.app), &call.ctx, &*object_api, false, -1).await.map_err(|error| call.fail_err(&error))?;
        for ch_entry in ch_entries.iter() {
            del_server_config_history(&call.ctx, &*object_api, &ch_entry.restore_id).await.map_err(|error| call.fail_err(&error))?;
        }
        call.ok()
    }

// RestoreConfigHistoryKVHandler - PUT /api/v1/config/history/{restoreId}: restores a config with KV settings for the
    // given KV id.
    pub(crate) async fn restore_config_history_kv_handler(&self, call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::CONFIG_UPDATE_ADMIN_ACTION).await?;
        let restore_id = call.var("restoreId");
        let kv_bytes = read_server_config_history(&AuthCtx::of(self.app), &call.ctx, &*object_api, &restore_id).await.map_err(|error| call.fail_err(&error))?;
        let mut config = read_server_config_with(self.app, &call.ctx, &*object_api, &[]).await.map_err(|error| call.fail_err(&error))?;
        config.read_config(&mut std::io::Cursor::new(&kv_bytes)).map_err(|error| call.fail_err(&error))?;
        validate_config(self.app, &call.ctx, &config, "").await.map_err(|error| call.fail_text(ERR_ADMIN_CONFIG_BAD_JSON, &error.to_string()))?;
        save_server_config_with(self.app.host_ports(), &call.ctx, &*object_api, &config).await.map_err(|error| call.fail_err(&error))?;
        let _ = del_server_config_history(&call.ctx, &*object_api, &restore_id).await; // Go ignores the returned error
        call.ok()
    }

// ListConfigHistoryKVHandler - GET /api/v1/config/history?count={count}: lists the KV ids (the latest ten without count).
    pub(crate) async fn list_config_history_kv_handler(&self, call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::CONFIG_UPDATE_ADMIN_ACTION).await?;
        let count = parse_history_count(&call.form("count")).map_err(|error| call.fail_text(ERR_INVALID_REQUEST, &error))?;
        let ch_entries = list_server_config_history(&AuthCtx::of(self.app), &call.ctx, &*object_api, true, count).await.map_err(|error| call.fail_err(&error))?;
        call.ok_json(&ch_entries)
    }

// HelpConfigKVHandler - GET /api/v1/config/help?subSys={subSys}&key={key}
    pub(crate) async fn help_config_kv_handler(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::CONFIG_UPDATE_ADMIN_ACTION).await?;
        let reader = get_help(&call.form("subSys"), &call.form("key"), call.request.has_form("env")).map_err(|error| call.fail_err(&error))?;
        call.ok_json(&reader)
    }

// SetConfigHandler - PUT /api/v1/config
    pub(crate) async fn set_config_handler(&self, mut call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::CONFIG_UPDATE_ADMIN_ACTION).await?;
        let kv_bytes = config_body(&mut call).await?;
        let mut config = new_server_config();
        config.read_config(&mut std::io::Cursor::new(&kv_bytes)).map_err(|error| call.fail_err(&error))?;
        validate_config(self.app, &call.ctx, &config, "").await.map_err(|error| call.fail_text(ERR_ADMIN_CONFIG_BAD_JSON, &error.to_string()))?;
        // Update the actual server config on disk.
        save_server_config_with(self.app.host_ports(), &call.ctx, &*object_api, &config).await.map_err(|error| call.fail_err(&error))?;
        // Write to the config input KV to history.
        save_server_config_history_with(self.app.host_ports(), &call.ctx, &*object_api, kv_bytes.to_vec()).await.map_err(|error| call.fail_err(&error))?;
        call.ok()
    }

// GetConfigHandler - GET /api/v1/config
    //
    // This endpoint is mainly for exporting and backing up the configuration.
    // Secrets are not redacted.
    pub(crate) async fn get_config_handler(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::CONFIG_UPDATE_ADMIN_ACTION).await?;
        let cfg = (*self.host.server_config.snapshot()).clone().unwrap_or_default();
        let mut text = String::new();
        let hkvs = config::HELP_SUB_SYS_MAP.read().get("").cloned().unwrap_or_default();
        for hkv in hkvs.iter() {
            // We ignore the error below, as we cannot get one.
            for item in cfg.get_subsys_info(&hkv.key, "", false).unwrap_or_default().iter() {
                item.write_to(&mut text, self.sub_sys_off(&hkv.key, item));
            }
        }
        call.ok_text(text)
    }

/// Whether a subsystem target is switched off in the exported config.
    fn sub_sys_off(&self, sub_sys: &str, item: &config::SubsysInfo) -> bool {
        match sub_sys {
            config::ETCD_SUB_SYS => !etcd::enabled(&item.config),
            config::STORAGE_CLASS_SUB_SYS => !storageclass::enabled(&item.config),
            config::POLICY_PLUGIN_SUB_SYS => !polplugin::enabled(&item.config),
            config::IDENTITY_OPEN_ID_SUB_SYS => !openid::enabled(&item.config),
            config::IDENTITY_LDAP_SUB_SYS => !xldap::enabled(&item.config),
            config::IDENTITY_TLS_SUB_SYS => !self.app.iam.iam_sys.sts_tls_config().read().enabled,
            config::IDENTITY_PLUGIN_SUB_SYS => !idplugin::enabled(&item.config),
            _ => item.config.get_value(config::ENABLE) == config::ENABLE_OFF,
        }
    }
}

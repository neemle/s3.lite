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
use crate::cmd::admin_handlers_config_kv::bad_config_err::BadConfigErr;
use crate::cmd::admin_handlers_config_kv::set_config_result::SetConfigResult;

/// The body of a config call (kv text, at most `maxEConfigJSONSize` bytes).
pub async fn config_body(call: &mut AdminCall) -> std::result::Result<bytes::Bytes, AdminErr> {
    if call.request.content_length() > MAX_E_CONFIG_JSON_SIZE as i64 || call.request.content_length() == -1 {
        return Err(call.fail(ERR_ADMIN_CONFIG_TOO_LARGE));
    }
    call.body(MAX_E_CONFIG_JSON_SIZE).await
}

/// 200 with the answer of a config change: whether the server has to restart for it to take effect.
pub(super) fn restart_reply(call: &AdminCall, restart: bool) -> AdminResult {
    call.ok_json(&serde_json::json!({ "restart": restart }))
}

/// Applies a changed config of a subsystem that can be applied while the server runs and tells the peers to reload it. The
/// config was validated before it was saved; what the applying still finds wrong is logged, as it is at the start of the
/// server (the config is saved, the call has succeeded).
pub(crate) async fn apply_dynamic(app: &'static AppState, _ctx: &Ctx, object_api: &dyn ObjectLayer, cfg: &config::Config, sub_sys: &str) {
    config_log_if(&GLOBAL_CONTEXT, ConfigApplier::new(app).apply_dynamic_config_for_sub_sys(&GLOBAL_CONTEXT, object_api, cfg, sub_sys).await, &[]);
    // Go ignores the per-peer errors.
    let _ = app.notify.notification_sys.signal_config_reload(sub_sys).await;
}

pub(crate) async fn set_config_kv(app: &AppState, ctx: &Ctx, object_api: &dyn ObjectLayer, kv_bytes: &[u8]) -> Result<SetConfigResult> {
    let mut ctx = ctx.clone();
    let mut result = SetConfigResult::default();
    result.cfg = read_server_config_with(app, &ctx, object_api, &[]).await?;

    result.dynamic = result.cfg.read_config(&mut std::io::Cursor::new(kv_bytes))?;

    let (sub_sys, _, _, sub_sys_err) = config::get_sub_sys(&String::from_utf8_lossy(kv_bytes));
    if let Some(err) = sub_sys_err {
        return Err(err);
    }
    result.sub_sys = sub_sys;

    // Every line was read by the config above, so every line names its subsystem and target.
    let tgts = config::parse_config_target_id(&mut std::io::Cursor::new(kv_bytes)).expect("the lines of the body name their targets");
    ctx = ctx.with_value(config::TargetsFromConfig(tgts));
    if let Err(verr) = validate_config(app, &ctx, &result.cfg, &result.sub_sys).await {
        return Err(anyhow::Error::new(BadConfigErr { err: verr }));
    }

    // Update the actual server config on disk.
    save_server_config_with(app.host_ports(), &ctx, object_api, &result.cfg).await?;

    // Write the config input KV to history.
    save_server_config_history_with(app.host_ports(), &ctx, object_api, kv_bytes.to_vec()).await?;
    Ok(result)
}

/// The subsystem and the target a `subsys[:target]` key names: `subsys:` is the default target, `subsys` all targets.
pub fn split_sub_sys_key(key: &str) -> (String, String) {
    match key.split_once(admin_types::SUB_SYSTEM_SEPARATOR) {
        Some((sub_sys, "")) => (sub_sys.to_string(), admin_types::DEFAULT.to_string()),
        Some((sub_sys, target)) => (sub_sys.to_string(), target.to_string()),
        None => (key.to_string(), String::new()),
    }
}

/// The `count` of a history listing: the latest ten when absent.
pub fn parse_history_count(count: &str) -> std::result::Result<i32, String> {
    if count.is_empty() {
        return Ok(10);
    }
    count.parse::<i32>().map_err(|error| error.to_string())
}

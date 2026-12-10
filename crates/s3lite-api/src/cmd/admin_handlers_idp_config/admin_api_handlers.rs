use crate::cmd::*;
use crate::cmd::rest_kit::{AdminCall, AdminResult};
use crate::internal::config;
use crate::admin_types;
use crate::pkg::{ldap, policy};
use crate::cmd::admin_handlers_idp_config::failable::Failable;
use crate::cmd::admin_handlers_idp_config::IdpKind;
use crate::cmd::admin_handlers_idp_config::idp_config::{handle_create_update_validation, idp_config_line, idp_config_type, idp_target};

impl AdminAPIHandlers {
// AddIdentityProviderCfg: adds a new IDP config for openid/ldap.
    //
    // PUT /api/v1/identity-providers/openid/dex1 -> create named config `dex1`
    //
    // PUT /api/v1/identity-providers/openid/_ -> create (default) named config `_`
    pub(crate) async fn add_identity_provider_cfg(&self, call: AdminCall) -> AdminResult {
        self.add_or_update_idp(call, false).await
    }

// UpdateIdentityProviderCfg: updates an existing IDP config for openid/ldap.
    //
    // POST /api/v1/identity-providers/openid/dex1 -> update named config `dex1`
    //
    // POST /api/v1/identity-providers/openid/_ -> update (default) named config `_`
    pub(crate) async fn update_identity_provider_cfg(&self, call: AdminCall) -> AdminResult {
        self.add_or_update_idp(call, true).await
    }

/// Adds or updates the config of an identity provider from the key-value text of the body. The sub-systems of the
    /// identity providers are not dynamic: the reply tells that a restart applies the change.
    async fn add_or_update_idp(&self, mut call: AdminCall, is_update: bool) -> AdminResult {
        let (object_api, _) = call.auth(policy::CONFIG_UPDATE_ADMIN_ACTION).await?;
        let kv = call.body_within(MAX_E_CONFIG_JSON_SIZE).await?;
        let kind = idp_config_type(&call)?;
        let sub_sys = kind.sub_sys();
        let cfg_target = idp_target(&call, kind)?;
        // Check that this is a valid Create vs Update API call.
        let server_config = (*self.host.server_config.snapshot()).clone().unwrap_or_default();
        let api_err_code = handle_create_update_validation(&self.app.iam, &server_config, kind, &cfg_target, is_update);
        if api_err_code != ERR_NONE {
            return Err(call.fail(api_err_code));
        }
        let cfg_data = idp_config_line(sub_sys, &cfg_target, &kv);
        let (mut config, stored) = call.or_fail(read_server_config_and_stored(&ConfigApplier::new(self.app), &call.ctx, &*object_api, &[]).await)?;
        // The sub-systems of the identity providers are not dynamic: nothing applies before the restart.
        call.or_fail(config.read_config(&mut std::io::Cursor::new(cfg_data.as_bytes())))?;
        self.validate_idp_config(&call, &config, sub_sys).await?;
        // Update the actual server config on disk, and write the config input to the history.
        call.or_fail(save_server_config_after_read(&AuthCtx::of(self.app), &call.ctx, &*object_api, &config, stored.as_deref()).await)?;
        call.or_fail(save_server_config_history_with(self.app.host_ports(), &call.ctx, &*object_api, cfg_data.into_bytes()).await)?;
        call.ok_json(&serde_json::json!({ "restart": true }))
    }

/// Validates the config of the sub-system: an LDAP validation error gets its own message.
    pub(crate) async fn validate_idp_config(&self, call: &AdminCall, cfg: &config::Config, sub_sys: &str) -> Failable<()> {
        let Err(error) = validate_config(self.app, &call.ctx, cfg, sub_sys).await else {
            return Ok(());
        };
        match s3lite_errkit::find::<_, ldap::Validation>(&error) {
            Some(validation_err) => Err(call.fail_text(ERR_ADMIN_CONFIG_LDAP_VALIDATION, &validation_err.format_error())),
            None => Err(call.fail_text(ERR_ADMIN_CONFIG_BAD_JSON, &error.to_string())),
        }
    }
}

impl AdminAPIHandlers {
// ListIdentityProviderCfg:
    //
    // GET /api/v1/identity-providers/openid -> lists openid provider configs.
    pub(crate) async fn list_identity_provider_cfg(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::CONFIG_UPDATE_ADMIN_ACTION).await?;
        let kind = idp_config_type(&call)?;
        let config = (*self.host.server_config.snapshot()).clone().unwrap_or_default();
        let cfg_list = match kind {
            IdpKind::OpenId => self.app.iam.iam_sys.open_id_config().read().get_config_list(&config),
            IdpKind::Ldap => self.app.iam.iam_sys.ldap_config().read().get_config_list(&config),
        };
        call.ok_json(&cfg_list.expect("the identity sub-systems are registered by the boot"))
    }

// GetIdentityProviderCfg:
    //
    // GET /api/v1/identity-providers/openid/dex_test
    pub(crate) async fn get_identity_provider_cfg(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::CONFIG_UPDATE_ADMIN_ACTION).await?;
        let kind = idp_config_type(&call)?;
        let cfg_name = call.var("name");
        let cfg_infos = self.idp_config_infos(&call, kind, &cfg_name)?;
        call.ok_json(&admin_types::IDPConfig { type_: kind.name().to_string(), name: cfg_name, info: cfg_infos })
    }

/// The configuration of one identity provider, as the server config and the environment give it.
    fn idp_config_infos(&self, call: &AdminCall, kind: IdpKind, cfg_name: &str) -> Failable<Vec<admin_types::IDPCfgInfo>> {
        let cfg = (*self.host.server_config.snapshot()).clone().unwrap_or_default();
        let infos = match kind {
            IdpKind::OpenId => self.app.iam.iam_sys.open_id_config().read().get_config_info(&cfg, cfg_name),
            IdpKind::Ldap => self.app.iam.iam_sys.ldap_config().read().get_config_info(&cfg, cfg_name),
        };
        // the only failure of the lookup is a target that is not configured
        infos.map_err(|_| call.fail(ERR_ADMIN_NO_SUCH_CONFIG_TARGET))
    }

// DeleteIdentityProviderCfg:
    //
    // DELETE /api/v1/identity-providers/openid/dex_test
    //
    // The sub-systems of the identity providers are not dynamic: the reply tells that a restart applies the change.
    pub(crate) async fn delete_identity_provider_cfg(&self, call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::CONFIG_UPDATE_ADMIN_ACTION).await?;
        let kind = idp_config_type(&call)?;
        let cfg_name = call.var("name");
        let sub_sys = kind.sub_sys();
        let cfg_infos = self.idp_config_infos(&call, kind, &cfg_name)?;
        if cfg_infos.iter().any(|ci| ci.is_cfg && ci.is_env) {
            return Err(call.fail(ERR_ADMIN_CONFIG_ENV_OVERRIDDEN));
        }
        let (mut config, stored) = call.or_fail(read_server_config_and_stored(&ConfigApplier::new(self.app), &call.ctx, &*object_api, &[]).await)?;
        let cfg_key = if cfg_name == admin_types::DEFAULT { sub_sys.to_string() } else { format!("{sub_sys}:{cfg_name}") };
        call.or_fail(config.del_kvs(&cfg_key))?;
        self.validate_idp_config(&call, &config, sub_sys).await?;
        call.or_fail(save_server_config_after_read(&AuthCtx::of(self.app), &call.ctx, &*object_api, &config, stored.as_deref()).await)?;
        call.ok_json(&serde_json::json!({ "restart": true }))
    }
}

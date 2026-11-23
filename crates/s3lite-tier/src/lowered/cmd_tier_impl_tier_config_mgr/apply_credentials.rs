use parking_lot::RwLock as PLRwLock;
use s3lite_admin_types as admin_types;
use crate::cmd::{
    HostPorts, ReplState, TierConfigMgr,
};
use base64::Engine;
use anyhow::{Error, Result};
use s3lite_types::reloc::usage::{
    ERR_TIER_INVALID_CONFIG,
    ERR_TIER_MISSING_CREDENTIALS,
};
use std::collections::HashMap;
use s3lite_time::Timestamp;

/// Replaces the credentials of the tier configuration with the ones of the request.
pub fn apply_new_credentials(config: &mut admin_types::TierConfig, tier_type: admin_types::TierType, creds: &admin_types::TierCreds) -> Result<()> {
    let invalid_config = || Error::new(ERR_TIER_INVALID_CONFIG.clone());
    match tier_type {
        admin_types::S3 => apply_s3_credentials(config.s3.as_mut().ok_or_else(invalid_config)?, creds),
        admin_types::AZURE => apply_azure_credentials(config.azure.as_mut().ok_or_else(invalid_config)?, creds),
        admin_types::GCS => {
            if creds.creds_json.is_empty() {
                // creds.CredsJSON == nil
                return Err(Error::new(ERR_TIER_MISSING_CREDENTIALS.clone()));
            }
            config.gcs.as_mut().ok_or_else(invalid_config)?.creds = base64::engine::general_purpose::URL_SAFE.encode(&creds.creds_json);
        }
        admin_types::SRV => {
            if creds.access_key.is_empty() || creds.secret_key.is_empty() {
                return Err(Error::new(ERR_TIER_MISSING_CREDENTIALS.clone()));
            }
            let srv = config.srv.as_mut().ok_or_else(invalid_config)?;
            srv.access_key = creds.access_key.clone();
            srv.secret_key = creds.secret_key.clone();
        }
        _ => {}
    }
    Ok(())
}

pub fn apply_s3_credentials(s3: &mut admin_types::TierS3, creds: &admin_types::TierCreds) {
    if creds.aws_role {
        s3.aws_role = true;
    }
    if !creds.aws_role_web_identity_token_file.is_empty() && !creds.aws_role_arn.is_empty() {
        s3.aws_role_arn = creds.aws_role_arn.clone();
        s3.aws_role_web_identity_token_file = creds.aws_role_web_identity_token_file.clone();
    }
    if !creds.access_key.is_empty() && !creds.secret_key.is_empty() {
        s3.access_key = creds.access_key.clone();
        s3.secret_key = creds.secret_key.clone();
    }
}

pub fn apply_azure_credentials(azure: &mut admin_types::TierAzure, creds: &admin_types::TierCreds) {
    if !creds.secret_key.is_empty() {
        azure.account_key = creds.secret_key.clone();
    }
    if !creds.az_sp.tenant_id.is_empty() {
        azure.sp_auth.tenant_id = creds.az_sp.tenant_id.clone();
    }
    if !creds.az_sp.client_id.is_empty() {
        azure.sp_auth.client_id = creds.az_sp.client_id.clone();
    }
    if !creds.az_sp.client_secret.is_empty() {
        azure.sp_auth.client_secret = creds.az_sp.client_secret.clone();
    }
}

// NewTierConfigMgr - creates new tier configuration manager,
pub fn new_tier_config_mgr(repl: &'static ReplState, host: HostPorts<'static>) -> TierConfigMgr {
    TierConfigMgr { host,
        repl,
        rw_mutex: PLRwLock::new(()),
        drivercache: PLRwLock::new(HashMap::new()),
        tiers: PLRwLock::new(HashMap::new()),
        last_refreshed_at: PLRwLock::new(Timestamp::default()),
    }
}

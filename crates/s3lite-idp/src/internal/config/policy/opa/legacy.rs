//! PORT OF go-src/internal/config/policy/opa/legacy.go (46 lines)
#![warn(unused_must_use)]
use crate::internal::config::policy::opa::config::{AUTH_TOKEN, Args, URL};
use crate::internal::config;

// Legacy OPA envs
pub(crate) const ENV_IAM_OPA_URL: &str = "S3LITE_IAM_OPA_URL";
pub(crate) const ENV_IAM_OPA_AUTH_TOKEN: &str = "S3LITE_IAM_OPA_AUTHTOKEN";

// SetPolicyOPAConfig - One time migration code needed, for migrating from older config to new for PolicyOPAConfig.
pub fn set_policy_opa_config(server_config: &mut config::Config, opa_args: &Args) {
    let Some(url) = opa_args.url.as_ref().filter(|url| url.string() != "") else {
        // Do not enable if opaArgs was empty.
        return;
    };
    server_config.entry(config::POLICY_OPA_SUB_SYS.to_string()).or_default().insert(
        config::DEFAULT.to_string(),
        config::KVS(vec![
            config::KV {
                key: URL.to_string(),
                value: url.string(),
                ..Default::default()
            },
            config::KV {
                key: AUTH_TOKEN.to_string(),
                value: opa_args.auth_token.clone(),
                ..Default::default()
            },
        ]),
    );
}

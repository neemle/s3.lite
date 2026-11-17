//! PORT OF go-src/internal/config/policy/opa/legacy.go (46 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;

// Legacy OPA envs
pub const EnvIamOpaURL: &str = "S3LITE_IAM_OPA_URL";
pub const EnvIamOpaAuthToken: &str = "S3LITE_IAM_OPA_AUTHTOKEN";

// SetPolicyOPAConfig - One time migration code needed, for migrating from older config to new for PolicyOPAConfig.
pub fn SetPolicyOPAConfig(s: &mut config::Config, opaArgs: &Args) {
    if opaArgs.URL.is_none() || opaArgs.URL.as_ref().unwrap().String() == "" {
        // Do not enable if opaArgs was empty.
        return;
    }
    s.get_mut(config::PolicyOPASubSys).unwrap().insert(
        config::Default.to_string(),
        config::KVS(vec![
            config::KV {
                Key: URL.to_string(),
                Value: opaArgs.URL.as_ref().unwrap().String(),
                ..Default::default()
            },
            config::KV {
                Key: AuthToken.to_string(),
                Value: opaArgs.AuthToken.clone(),
                ..Default::default()
            },
        ]),
    );
}

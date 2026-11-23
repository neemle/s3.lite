use crate::pkg::net as xnet;
use crate::internal::arn;

// What the config and the environment say about the plugin (not validated against the endpoint yet).
pub(super) struct PluginSettings {
    pub(super) url: xnet::URL,
    pub(super) auth_token: String,
    pub(super) role_policy: String,
    pub(super) role_arn: arn::ARN,
}

use crate::internal::logger::config::webhook_env::WebhookEnv;

// One webhook sub-system: its name, the prefix of its target names and its ENVs.
pub(super) struct WebhookSpec {
    pub(super) sub_sys: &'static str,
    pub(super) name_prefix: &'static str,
    pub(super) env: WebhookEnv,
}

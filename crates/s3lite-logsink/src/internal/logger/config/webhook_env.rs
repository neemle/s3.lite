
// Names of the ENVs that override the settings of one webhook sub-system.
pub(super) struct WebhookEnv {
    pub(super) enable: &'static str,
    pub(super) endpoint: &'static str,
    pub(super) client_cert: &'static str,
    pub(super) client_key: &'static str,
    pub(super) queue_size: &'static str,
    pub(super) batch_size: &'static str,
    pub(super) max_retry: &'static str,
    pub(super) retry_interval: &'static str,
    pub(super) http_timeout: &'static str,
    pub(super) auth_token: &'static str,
    pub(super) queue_dir: &'static str,
    // only the logger webhook has a proxy setting
    pub(super) proxy: Option<&'static str>,
}

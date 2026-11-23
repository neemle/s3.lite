use crate::admin_types;

#[derive(Debug, Clone, Default)]
pub struct HealInitParams {
    pub bucket: String,
    pub obj_prefix: String,
    pub hs: admin_types::HealOpts,
    pub client_token: String,
    pub force_start: bool,
    pub force_stop: bool,
}

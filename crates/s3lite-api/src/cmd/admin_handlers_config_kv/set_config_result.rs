use crate::internal::config;

#[derive(Default)]
pub(crate) struct SetConfigResult {
    pub cfg: config::Config,
    pub sub_sys: String,
    pub dynamic: bool,
}

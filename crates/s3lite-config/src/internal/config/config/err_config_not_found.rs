use crate::internal::config::config::ErrorConfig;
use crate::internal::config::config::ErrConfigGeneric;

/// ErrConfigNotFound is an error to indicate
/// that a config parameter is not found
#[derive(Debug, Clone, Default)]
pub struct ErrConfigNotFound {
    pub err_config_generic: ErrConfigGeneric,
}

impl ErrorConfig for ErrConfigNotFound {
    fn set_msg(&mut self, message: String) {
        self.err_config_generic.set_msg(message);
    }
}

impl ErrConfigNotFound {
pub fn error(&self) -> String {
        self.err_config_generic.error()
    }
}

impl std::fmt::Display for ErrConfigNotFound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.err_config_generic.msg)
    }
}

impl std::error::Error for ErrConfigNotFound {}

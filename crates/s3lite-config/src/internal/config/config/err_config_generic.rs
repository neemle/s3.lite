use crate::internal::config::config::ErrorConfig;

/// ErrConfigGeneric is a generic config type
#[derive(Debug, Clone, Default)]
pub struct ErrConfigGeneric {
    pub msg: String,
}

impl ErrorConfig for ErrConfigGeneric {
    fn set_msg(&mut self, message: String) {
        self.msg = message;
    }
}

impl ErrConfigGeneric {
pub fn set_msg(&mut self, message: String) {
        self.msg = message;
    }

pub fn error(&self) -> String {
        self.msg.clone()
    }
}

impl std::fmt::Display for ErrConfigGeneric {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.msg)
    }
}

impl std::error::Error for ErrConfigGeneric {}

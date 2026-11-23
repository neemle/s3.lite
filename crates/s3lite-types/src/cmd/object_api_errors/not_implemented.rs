
// NotImplemented If a feature is not implemented
#[derive(Debug, Clone, Default)]
pub struct NotImplemented {
    pub message: String,
}

impl NotImplemented {
pub fn error(&self) -> String {
        let not_implemented = self;
        not_implemented.message.clone()
    }
}

impl std::fmt::Display for NotImplemented {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for NotImplemented {}

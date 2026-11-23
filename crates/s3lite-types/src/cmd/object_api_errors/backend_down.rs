
// BackendDown is returned for network errors
#[derive(Debug, Clone, Default)]
pub struct BackendDown {
    pub err: String,
}

impl BackendDown {
pub fn error(&self) -> String {
        let backend_down = self;
        backend_down.err.clone()
    }
}

impl std::fmt::Display for BackendDown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for BackendDown {}

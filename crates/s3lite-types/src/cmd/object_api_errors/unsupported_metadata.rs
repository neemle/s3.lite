
// UnsupportedMetadata - unsupported metadata
#[derive(Debug, Clone, Default)]
pub struct UnsupportedMetadata {}

impl UnsupportedMetadata {
pub fn error(&self) -> String {
        "Unsupported headers in Metadata".to_string()
    }
}

impl std::fmt::Display for UnsupportedMetadata {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for UnsupportedMetadata {}

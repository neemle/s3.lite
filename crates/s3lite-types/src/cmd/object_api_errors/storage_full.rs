
// StorageFull storage ran out of space.
#[derive(Debug, Clone, Default)]
pub struct StorageFull {}

impl StorageFull {
pub fn error(&self) -> String {
        "Storage reached its minimum free drive threshold.".to_string()
    }
}

impl std::fmt::Display for StorageFull {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for StorageFull {}

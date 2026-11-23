
// ReplicationPermissionCheck - Check if error type is ReplicationPermissionCheck.
#[derive(Debug, Clone, Default)]
pub struct ReplicationPermissionCheck {}

impl ReplicationPermissionCheck {
pub fn error(&self) -> String {
        "Replication permission validation requests cannot be completed".to_string()
    }
}

impl std::fmt::Display for ReplicationPermissionCheck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for ReplicationPermissionCheck {}

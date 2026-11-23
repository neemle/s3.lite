
// SlowDown  too many file descriptors open or backend busy .
#[derive(Debug, Clone, Default)]
pub struct SlowDown {}

impl SlowDown {
pub fn error(&self) -> String {
        "Please reduce your request rate".to_string()
    }
}

impl std::fmt::Display for SlowDown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for SlowDown {}

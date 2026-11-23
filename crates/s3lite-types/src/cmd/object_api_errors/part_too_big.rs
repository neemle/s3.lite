
// PartTooBig returned if size of part is bigger than the allowed limit.
#[derive(Debug, Clone, Default)]
pub struct PartTooBig {}

impl PartTooBig {
pub fn error(&self) -> String {
        "Part size bigger than the allowed limit".to_string()
    }
}

impl std::fmt::Display for PartTooBig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for PartTooBig {}


#[derive(Debug, Clone, Default)]
pub struct IamRevisionBatchError {
    pub failures: Vec<String>,
}

impl IamRevisionBatchError {
    pub fn error(&self) -> String {
        "IAM revision batch: ".to_string() + &self.failures.join("; ")
    }
}

impl std::fmt::Display for IamRevisionBatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for IamRevisionBatchError {}

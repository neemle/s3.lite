
// PreConditionFailed - Check if copy precondition failed
#[derive(Debug, Clone, Default)]
pub struct PreConditionFailed {}

impl PreConditionFailed {
pub fn error(&self) -> String {
        "At least one of the pre-conditions you specified did not hold".to_string()
    }
}

impl std::fmt::Display for PreConditionFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for PreConditionFailed {}

use crate::prelude::*;

#[derive(Debug)]
pub(crate) struct BadConfigErr {
    pub err: Error,
}

impl BadConfigErr {
// Error - return the error message
    pub fn error(&self) -> String {
        self.err.to_string()
    }
}

impl std::fmt::Display for BadConfigErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}

impl std::error::Error for BadConfigErr {}

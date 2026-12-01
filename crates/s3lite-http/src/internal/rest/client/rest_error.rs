
#[derive(Debug, Clone)]
pub struct RestError(pub String);

impl RestError {
pub fn error(&self) -> String {
        self.0.clone()
    }

pub fn timeout(&self) -> bool {
        true
    }
}

impl std::fmt::Display for RestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for RestError {}

#[cfg(test)]
mod tests;

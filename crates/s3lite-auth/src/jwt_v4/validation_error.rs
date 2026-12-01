
/// A ValidationError is returned for the jwt parsing/validation failures.
#[derive(Debug)]
pub struct ValidationError {
    /// The error from the key function / signature check / claims validation (Go: Inner).
    pub inner: Option<anyhow::Error>,
    /// Bit field of ValidationError* flags.
    pub errors: u32,
    pub text: String,
}

impl Default for ValidationError {
    fn default() -> Self {
        ValidationError {
            inner: None,
            errors: 0,
            text: String::new(),
        }
    }
}

impl ValidationError {
/// Error is the implementation of the err interface.
    pub fn error(&self) -> String {
        match &self.inner {
            Some(inner) => inner.to_string(),
            None => {
                if self.text != "" {
                    self.text.clone()
                } else {
                    "token is invalid".to_string()
                }
            }
        }
    }

/// Is checks if this ValidationError is of the supplied error (flag set).
    pub fn is(&self, flags: u32) -> bool {
        self.errors & flags != 0
    }

/// valid reports whether no flags are set.
    pub fn valid(&self) -> bool {
        self.errors == 0
    }
}

impl std::fmt::Display for ValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.error())
    }
}

impl std::error::Error for ValidationError {}
#[cfg(test)]
#[path = "validation_error_tests.rs"]
mod validation_error_tests;

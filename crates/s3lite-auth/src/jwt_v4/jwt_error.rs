
// Generic claims validation error

/// Simple string error used for the package level error variables.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct JwtError(pub &'static str);

impl std::fmt::Display for JwtError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for JwtError {}
#[cfg(test)]
#[path = "jwt_error_tests.rs"]
mod jwt_error_tests;

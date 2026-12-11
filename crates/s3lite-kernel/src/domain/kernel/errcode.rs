//! The codes of the server's own errors: a common prefix and a name.

/// The prefix of the server's own error codes: `XS3liteBackendDown` is the code `BackendDown`.
pub const OWN_CODE_PREFIX: &str = "XS3lite";

/// The code of the server's own error `rest`, for a code known only at run time.
pub fn error_code(rest: &str) -> String {
    format!("{OWN_CODE_PREFIX}{rest}")
}

/// The part of `code` behind the prefix of the server's own codes; `None` for a code that is not one of them.
pub fn strip_error_prefix(code: &str) -> Option<&str> {
    code.strip_prefix(OWN_CODE_PREFIX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_the_prefix_and_the_name() {
        assert_eq!(error_code("BackendDown"), "XS3liteBackendDown");
        assert_eq!(strip_error_prefix("XS3liteBackendDown"), Some("BackendDown"));
        assert_eq!(strip_error_prefix("BackendDown"), None);
    }
}

//! Text parsers whose accepted spelling is part of the product behaviour (headers, query values, CLI flags)
//! and that the standard library parses more narrowly.

/// Returned by [`parse_bool`] for text that is not one of the accepted boolean spellings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseBoolError(String);

impl std::fmt::Display for ParseBoolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid boolean value {:?}", self.0)
    }
}

impl std::error::Error for ParseBoolError {}

/// Parses a boolean the way Go's `strconv.ParseBool` does: `1`, `t`, `T`, `TRUE`, `true`, `True` are true and
/// `0`, `f`, `F`, `FALSE`, `false`, `False` are false. `str::parse::<bool>` accepts only `true` and `false`,
/// while clients send `1` and `t` in flags such as `x-minio-force-delete`.
pub fn parse_bool(text: &str) -> Result<bool, ParseBoolError> {
    match text {
        "1" | "t" | "T" | "TRUE" | "true" | "True" => Ok(true),
        "0" | "f" | "F" | "FALSE" | "false" | "False" => Ok(false),
        _ => Err(ParseBoolError(text.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_the_reference_spellings() {
        for text in ["1", "t", "T", "TRUE", "true", "True"] {
            assert_eq!(parse_bool(text), Ok(true), "{text}");
        }
        for text in ["0", "f", "F", "FALSE", "false", "False"] {
            assert_eq!(parse_bool(text), Ok(false), "{text}");
        }
    }

    #[test]
    fn rejects_everything_else() {
        for text in ["", "yes", "on", "tRuE", " true", "2"] {
            assert!(parse_bool(text).is_err(), "{text:?}");
        }
    }
}

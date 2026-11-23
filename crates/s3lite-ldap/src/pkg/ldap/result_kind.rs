
// ---------------------------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------------------------

/// Result - type for high-level names for the validation status of the config.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ResultKind(pub &'static str);

impl Default for ResultKind {
    fn default() -> ResultKind {
        ResultKind("")
    }
}

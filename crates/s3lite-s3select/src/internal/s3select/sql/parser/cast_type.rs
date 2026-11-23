
// CastType is the type CAST converts to; DECIMAL and NUMERIC parse but cast nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CastType {
    Bool,
    Int,
    String,
    Float,
    Timestamp,
    Unimplemented,
}

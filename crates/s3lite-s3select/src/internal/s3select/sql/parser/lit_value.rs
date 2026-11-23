
// LitValue represents a literal value parsed from the sql
#[derive(Debug, Clone)]
pub(crate) enum LitValue {
    Float(f64),
    // integers are floats too (to avoid value out of range): a literal that does not fit an int64 is a float
    Int(f64),
    String(String),
    Boolean(bool),
    Null,
    Missing,
}

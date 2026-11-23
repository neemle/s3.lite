
// Value arithmetic functions: we do not expose them outside the
// module. All arithmetic works only on numeric values with automatic
// promotion to the "larger" type that can represent the value. TODO:
// Add support for large number arithmetic.

// Supported arithmetic operators
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArithOp {
    Plus,
    Minus,
    Divide,
    Multiply,
    Modulo,
}

impl ArithOp {
// the operator of one of the arithmetic symbols of the grammar
    pub(crate) fn from_symbol(symbol: &str) -> ArithOp {
        match symbol {
            "+" => ArithOp::Plus,
            "-" => ArithOp::Minus,
            "/" => ArithOp::Divide,
            "*" => ArithOp::Multiply,
            _ => ArithOp::Modulo,
        }
    }
}

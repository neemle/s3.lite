use crate::internal::s3select::sql::value::ArithOp;
use crate::internal::s3select::sql::parser::MultOp;

// Grammar for Operand:
//
// operand → multOp ( ("-" | "+") multOp )*
// multOp  → unary ( ("/" | "*" | "%") unary )*
// unary   → "-" unary | primary
// primary → Value | Variable | "(" expression ")"
//

// An Operand is a single term followed by an optional sequence of terms separated by +/-
#[derive(Debug, Clone)]
pub(crate) struct Operand {
    pub left: MultOp,
    pub right: Vec<(ArithOp, MultOp)>,
}

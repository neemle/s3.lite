use crate::internal::s3select::sql::parser::Operand;

// Between represents the RHS of a BETWEEN expression
#[derive(Debug, Clone)]
pub(crate) struct Between {
    pub not: bool,
    pub start: Operand,
    pub end: Operand,
}

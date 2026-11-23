use crate::internal::s3select::sql::parser::Operand;

// Like represents the RHS of a LIKE expression
#[derive(Debug, Clone)]
pub(crate) struct Like {
    pub not: bool,
    pub pattern: Operand,
    pub escape_char: Option<Operand>,
}

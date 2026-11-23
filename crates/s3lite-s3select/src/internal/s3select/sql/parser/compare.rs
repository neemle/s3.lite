use crate::internal::s3select::sql::value::CompareOperator;
use crate::internal::s3select::sql::parser::Operand;

// Compare represents the RHS of a comparison expression
#[derive(Debug, Clone)]
pub(crate) struct Compare {
    pub operator: CompareOperator,
    pub operand: Operand,
}

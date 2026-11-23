use crate::internal::s3select::sql::parser::Expression;

// ListExpr represents a literal list with elements as expressions.
#[derive(Debug, Clone)]
pub(crate) struct ListExpr {
    pub elements: Vec<Expression>,
}

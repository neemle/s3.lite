use crate::internal::s3select::sql::parser::Expression;

// AliasedExpression is an expression that can be optionally named
#[derive(Debug, Clone)]
pub(crate) struct AliasedExpression {
    pub expression: Expression,
    pub as_: String,
}

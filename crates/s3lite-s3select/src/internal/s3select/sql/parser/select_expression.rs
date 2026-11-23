use crate::internal::s3select::sql::parser::AliasedExpression;

// SelectExpression represents the items requested in the select statement (`all` is `*`, then there are no
// expressions)
#[derive(Debug, Clone)]
pub(crate) struct SelectExpression {
    pub all: bool,
    pub expressions: Vec<AliasedExpression>,
}

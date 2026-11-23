use crate::internal::s3select::sql::parser::JSONPath;

// TableExpression represents the FROM clause
#[derive(Debug, Clone)]
pub(crate) struct TableExpression {
    pub table: JSONPath,
    pub as_: String,
}

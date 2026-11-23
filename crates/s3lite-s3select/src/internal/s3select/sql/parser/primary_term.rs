use crate::internal::s3select::sql::parser::JSONPath;
use crate::internal::s3select::sql::parser::ListExpr;
use crate::internal::s3select::sql::parser::FuncExpr;
use crate::internal::s3select::sql::parser::LitValue;

// PrimaryTerm represents a Value, Path expression, a Sub-expression or a function call.
#[derive(Debug, Clone)]
pub(crate) enum PrimaryTerm {
    Value(LitValue),
    Path(JSONPath),
    // a parenthesized expression is a list of one element
    List(ListExpr),
    Func(Box<FuncExpr>),
}

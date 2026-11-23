use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};
use crate::internal::s3select::sql::parser::json_path::JSONPath;
use crate::internal::s3select::sql::parser::list_expr::ListExpr;
use crate::internal::s3select::sql::parser::func_expr::FuncExpr;
use crate::internal::s3select::sql::parser::lit_value::LitValue;

// PrimaryTerm represents a Value, Path expression, a Sub-expression or a function call.
#[derive(Debug, Clone)]
pub(crate) enum PrimaryTerm {
    Value(LitValue),
    Path(JSONPath),
    // a parenthesized expression is a list of one element
    List(ListExpr),
    Func(Box<FuncExpr>),
}

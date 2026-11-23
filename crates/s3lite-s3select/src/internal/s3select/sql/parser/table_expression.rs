use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};
use crate::internal::s3select::sql::parser::json_path::JSONPath;

// TableExpression represents the FROM clause
#[derive(Debug, Clone)]
pub(crate) struct TableExpression {
    pub table: JSONPath,
    pub as_: String,
}

use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};
use crate::internal::s3select::sql::parser::expression::Expression;

// AliasedExpression is an expression that can be optionally named
#[derive(Debug, Clone)]
pub(crate) struct AliasedExpression {
    pub expression: Expression,
    pub as_: String,
}

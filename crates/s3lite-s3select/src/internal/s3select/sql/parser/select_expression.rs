use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};
use crate::internal::s3select::sql::parser::aliased_expression::AliasedExpression;

// SelectExpression represents the items requested in the select statement (`all` is `*`, then there are no
// expressions)
#[derive(Debug, Clone)]
pub(crate) struct SelectExpression {
    pub all: bool,
    pub expressions: Vec<AliasedExpression>,
}

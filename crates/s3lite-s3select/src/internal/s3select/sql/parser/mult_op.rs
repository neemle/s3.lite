use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};
use crate::internal::s3select::sql::parser::unary_term::UnaryTerm;

// MultOp represents a single term followed by an optional sequence of terms separated by *, / or % operators.
#[derive(Debug, Clone)]
pub(crate) struct MultOp {
    pub left: UnaryTerm,
    pub right: Vec<(ArithOp, UnaryTerm)>,
}

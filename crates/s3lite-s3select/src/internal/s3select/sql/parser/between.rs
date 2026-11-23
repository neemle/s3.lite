use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};
use crate::internal::s3select::sql::parser::operand::Operand;

// Between represents the RHS of a BETWEEN expression
#[derive(Debug, Clone)]
pub(crate) struct Between {
    pub not: bool,
    pub start: Operand,
    pub end: Operand,
}
